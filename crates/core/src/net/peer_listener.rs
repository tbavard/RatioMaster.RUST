//! Accepts incoming connections on the announced port and answers BitTorrent handshakes, so the port looks
//! open to peers and trackers that probe it. One listener serves every torrent announced on its port, each
//! with its own peer id, as a real client does.

use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Semaphore;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

const PROTOCOL: &[u8] = b"BitTorrent protocol";
const INFO_HASH_END: usize = 48;
const MAX_PENDING_CONNECTIONS: usize = 64;
const READ_TIMEOUT: Duration = Duration::from_secs(5);
const DRAIN_TIMEOUT: Duration = Duration::from_secs(2);

type Torrents = Arc<Mutex<HashMap<[u8; 20], [u8; 20]>>>;

struct Listener {
    port: u16,
    torrents: Torrents,
    cancel: CancellationToken,
    task: Mutex<Option<JoinHandle<()>>>,
}

/// The listeners of the process, one per port.
#[derive(Clone, Default)]
pub struct PeerListenerRegistry {
    listeners: Arc<Mutex<HashMap<u16, Arc<Listener>>>>,
}

impl PeerListenerRegistry {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Answers for this torrent on the port, sharing the listener with the other torrents announced on it;
    /// port 0 opens a new listener on a port the system picks. Returns `None` when the port cannot be bound.
    /// Must be called inside a tokio runtime.
    #[must_use]
    pub fn register(&self, port: u16, info_hash: [u8; 20], peer_id: &[u8]) -> Option<Registration> {
        let mut listeners = self.listeners.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let listener = match listeners.get(&port).filter(|_| port != 0) {
            Some(existing) => existing.clone(),
            None => {
                let listener = Arc::new(start(port)?);
                listeners.insert(listener.port, listener.clone());
                listener
            }
        };
        let mut normalized = [0u8; 20];
        let count = peer_id.len().min(20);
        normalized[..count].copy_from_slice(&peer_id[..count]);
        lock(&listener.torrents).insert(info_hash, normalized);
        Some(Registration {
            registry: self.clone(),
            port: listener.port,
            info_hash,
            released: false,
        })
    }

    #[must_use]
    pub fn is_listening(&self, port: u16) -> bool {
        lock(&self.listeners).contains_key(&port)
    }

    fn unregister(&self, port: u16, info_hash: &[u8; 20]) -> Option<JoinHandle<()>> {
        let mut listeners = lock(&self.listeners);
        let listener = listeners.get(&port)?.clone();
        let mut torrents = lock(&listener.torrents);
        torrents.remove(info_hash);
        if !torrents.is_empty() {
            return None;
        }
        drop(torrents);
        listeners.remove(&port);
        listener.cancel.cancel();
        lock(&listener.task).take()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Stops answering for the torrent when released or dropped.
pub struct Registration {
    registry: PeerListenerRegistry,
    port: u16,
    info_hash: [u8; 20],
    released: bool,
}

impl Registration {
    #[must_use]
    pub fn port(&self) -> u16 {
        self.port
    }

    /// Stops answering for the torrent; when it was the last one, waits until the port is free.
    pub async fn release(mut self) {
        self.released = true;
        if let Some(task) = self.registry.unregister(self.port, &self.info_hash) {
            let _ = tokio::time::timeout(Duration::from_secs(2), task).await;
        }
    }
}

impl Drop for Registration {
    fn drop(&mut self) {
        if !self.released {
            self.registry.unregister(self.port, &self.info_hash);
        }
    }
}

fn bind(port: u16) -> std::io::Result<std::net::TcpListener> {
    let socket = socket2::Socket::new(
        socket2::Domain::IPV4,
        socket2::Type::STREAM,
        Some(socket2::Protocol::TCP),
    )?;
    exclusive_address_use(&socket)?;
    socket.set_nonblocking(true)?;
    socket.bind(&SocketAddr::from((Ipv4Addr::UNSPECIFIED, port)).into())?;
    socket.listen(1024)?;
    Ok(socket.into())
}

/// Exclusive, so no other socket can bind the same port on a more specific address and take its connections.
#[cfg(windows)]
#[allow(unsafe_code)]
fn exclusive_address_use(socket: &socket2::Socket) -> std::io::Result<()> {
    use std::os::windows::io::AsRawSocket;
    use windows_sys::Win32::Networking::WinSock::{SO_EXCLUSIVEADDRUSE, SOL_SOCKET, setsockopt};
    let enabled: i32 = 1;
    #[allow(clippy::cast_possible_truncation)]
    let raw = socket.as_raw_socket() as usize;
    // SAFETY: the socket handle is valid for the duration of the call and the option value is a 4-byte integer.
    let result = unsafe {
        setsockopt(
            raw,
            SOL_SOCKET,
            SO_EXCLUSIVEADDRUSE,
            (&raw const enabled).cast::<u8>(),
            4,
        )
    };
    if result == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

#[cfg(not(windows))]
fn exclusive_address_use(socket: &socket2::Socket) -> std::io::Result<()> {
    socket.set_reuse_address(true)
}

fn start(port: u16) -> Option<Listener> {
    let std_listener = bind(port).ok()?;
    let listener = TcpListener::from_std(std_listener).ok()?;
    let port = listener.local_addr().ok()?.port();
    let torrents: Torrents = Arc::default();
    let cancel = CancellationToken::new();
    let task = tokio::spawn(accept_loop(listener, torrents.clone(), cancel.clone()));
    Some(Listener {
        port,
        torrents,
        cancel,
        task: Mutex::new(Some(task)),
    })
}

async fn accept_loop(listener: TcpListener, torrents: Torrents, cancel: CancellationToken) {
    let slots = Arc::new(Semaphore::new(MAX_PENDING_CONNECTIONS));
    loop {
        let accepted = tokio::select! {
            () = cancel.cancelled() => return,
            accepted = listener.accept() => accepted,
        };
        let Ok((stream, _)) = accepted else {
            // A single failed accept must not silence the listener for good.
            tokio::select! {
                () = cancel.cancelled() => return,
                () = tokio::time::sleep(Duration::from_millis(200)) => continue,
            }
        };
        let Ok(permit) = slots.clone().try_acquire_owned() else {
            continue;
        };
        let torrents = torrents.clone();
        let cancel = cancel.clone();
        tokio::spawn(async move {
            tokio::select! {
                () = cancel.cancelled() => {}
                () = handle(stream, &torrents) => {}
            }
            drop(permit);
        });
    }
}

/// The info hash ends at byte 48: answer then, without waiting for the peer id some peers send late.
async fn handle(mut stream: TcpStream, torrents: &Torrents) {
    let mut buffer = [0u8; INFO_HASH_END];
    let Ok(Ok(_)) = tokio::time::timeout(READ_TIMEOUT, stream.read_exact(&mut buffer)).await else {
        return;
    };
    if usize::from(buffer[0]) == PROTOCOL.len() && &buffer[1..20] == PROTOCOL {
        let mut info_hash = [0u8; 20];
        info_hash.copy_from_slice(&buffer[28..48]);
        let peer_id = lock(torrents).get(&info_hash).copied();
        if let Some(peer_id) = peer_id {
            let answer = handshake(&info_hash, &peer_id);
            if tokio::time::timeout(READ_TIMEOUT, stream.write_all(&answer))
                .await
                .is_err()
            {
                return;
            }
        }
    }
    close_gracefully(stream).await;
}

/// Closing a socket that still holds unread bytes sends a reset, which can make the peer drop our answer
/// before reading it. Finish sending, then drain until the peer closes or a short delay passes.
async fn close_gracefully(mut stream: TcpStream) {
    let _ = stream.shutdown().await;
    let mut scratch = [0u8; 1024];
    let _ = tokio::time::timeout(DRAIN_TIMEOUT, async {
        while let Ok(read) = stream.read(&mut scratch).await {
            if read == 0 {
                break;
            }
        }
    })
    .await;
}

/// The 68-byte handshake: no extension bits, the peer's info hash echoed back and our peer id.
#[must_use]
pub fn handshake(info_hash: &[u8; 20], peer_id: &[u8; 20]) -> [u8; 68] {
    let mut answer = [0u8; 68];
    answer[0] = 19;
    answer[1..20].copy_from_slice(PROTOCOL);
    answer[28..48].copy_from_slice(info_hash);
    answer[48..68].copy_from_slice(peer_id);
    answer
}
