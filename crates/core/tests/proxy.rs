#[path = "support/raw_http_server.rs"]
mod raw_http_server;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use ratiomaster_core::clients::ClientProfile;
use ratiomaster_core::net::{ProxySettings, ProxyType};
use ratiomaster_core::tracker::TrackerClient;
use ratiomaster_core::tracker::http::HttpTrackerClient;
use ratiomaster_core::tracker_url::TrackerUrl;
use raw_http_server::{latin1, ok};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

/// A fake proxy that records the handshake it receives, then answers the HTTP request itself.
struct FakeProxy {
    port: u16,
    handshake: Arc<Mutex<Vec<u8>>>,
    request: Arc<Mutex<String>>,
}

async fn read(stream: &mut TcpStream, log: &Arc<Mutex<Vec<u8>>>, count: usize) -> Vec<u8> {
    let mut buffer = vec![0u8; count];
    stream.read_exact(&mut buffer).await.unwrap();
    log.lock().unwrap().extend_from_slice(&buffer);
    buffer
}

async fn read_head(stream: &mut TcpStream, log: &Arc<Mutex<Vec<u8>>>) {
    let mut one = [0u8; 1];
    while !latin1(&log.lock().unwrap()).ends_with("\r\n\r\n") {
        stream.read_exact(&mut one).await.unwrap();
        log.lock().unwrap().push(one[0]);
    }
}

impl FakeProxy {
    async fn start<F, Fut>(handshake: F) -> Self
    where
        F: FnOnce(TcpStream, Arc<Mutex<Vec<u8>>>) -> Fut + Send + 'static,
        Fut: Future<Output = TcpStream> + Send,
    {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let log = Arc::new(Mutex::new(Vec::new()));
        let request = Arc::new(Mutex::new(String::new()));
        let (log_clone, request_clone) = (log.clone(), request.clone());
        tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut stream = handshake(stream, log_clone).await;
            let mut data = Vec::new();
            let mut one = [0u8; 1];
            while !latin1(&data).ends_with("\r\n\r\n") {
                match stream.read(&mut one).await {
                    Ok(1) => data.push(one[0]),
                    _ => return,
                }
            }
            *request_clone.lock().unwrap() = latin1(&data);
            let _ = stream.write_all(&ok(b"d8:completei5ee", "")).await;
        });
        Self {
            port,
            handshake: log,
            request,
        }
    }

    async fn ask(&self, kind: ProxyType, user: Option<&str>, password: Option<&str>) -> Result<i64, String> {
        let proxy = ProxySettings {
            kind,
            host: "127.0.0.1".into(),
            port: i32::from(self.port),
            user_name: user.map(str::to_owned),
            password: password.map(str::to_owned),
        };
        let profile = ClientProfile {
            name: "x".into(),
            headers: "Host: {host}\r\n".into(),
            ..ClientProfile::default()
        };
        let url = TrackerUrl::parse("http://tracker.example:6969/announce?a=%2D").unwrap();
        HttpTrackerClient::new(proxy, false)
            .with_timeout(Duration::from_secs(10))
            .request(&url, &profile)
            .await
            .map(|reply| reply.get_int("complete").unwrap_or(-1))
            .map_err(|e| e.0)
    }

    fn handshake(&self) -> Vec<u8> {
        self.handshake.lock().unwrap().clone()
    }

    fn request(&self) -> String {
        self.request.lock().unwrap().clone()
    }
}

#[tokio::test]
async fn socks5_lets_the_proxy_resolve_the_tracker_name() {
    let proxy = FakeProxy::start(|mut stream, log| async move {
        read(&mut stream, &log, 3).await;
        stream.write_all(&[5, 0]).await.unwrap();
        let head = read(&mut stream, &log, 5).await;
        read(&mut stream, &log, usize::from(head[4]) + 2).await;
        stream.write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0]).await.unwrap();
        stream
    })
    .await;
    assert_eq!(proxy.ask(ProxyType::Socks5, None, None).await.unwrap(), 5);
    let mut expected = vec![5, 1, 0, 5, 1, 0, 3, 15];
    expected.extend_from_slice(b"tracker.example");
    expected.extend_from_slice(&[0x1B, 0x39]);
    assert_eq!(proxy.handshake(), expected);
    assert!(
        proxy
            .request()
            .starts_with("GET /announce?a=%2D HTTP/1.1\r\nHost: tracker.example:6969\r\n")
    );
}

#[tokio::test]
async fn socks5_sends_the_user_name_and_password() {
    let proxy = FakeProxy::start(|mut stream, log| async move {
        read(&mut stream, &log, 4).await;
        stream.write_all(&[5, 2]).await.unwrap();
        read(&mut stream, &log, 6).await;
        stream.write_all(&[1, 0]).await.unwrap();
        let head = read(&mut stream, &log, 5).await;
        read(&mut stream, &log, usize::from(head[4]) + 2).await;
        stream
            .write_all(&[5, 0, 0, 3, 3, b'a', b'b', b'c', 0, 0])
            .await
            .unwrap();
        stream
    })
    .await;
    proxy.ask(ProxyType::Socks5, Some("u"), Some("pw")).await.unwrap();
    assert_eq!(proxy.handshake()[..10], [5, 2, 0, 2, 1, 1, b'u', 2, b'p', b'w']);
}

#[tokio::test]
async fn a_refusing_socks5_proxy_is_explained() {
    let proxy = FakeProxy::start(|mut stream, log| async move {
        read(&mut stream, &log, 3).await;
        stream.write_all(&[5, 0]).await.unwrap();
        let head = read(&mut stream, &log, 5).await;
        read(&mut stream, &log, usize::from(head[4]) + 2).await;
        stream.write_all(&[5, 5, 0, 1, 0, 0, 0, 0, 0, 0]).await.unwrap();
        stream
    })
    .await;
    let error = proxy.ask(ProxyType::Socks5, None, None).await.unwrap_err();
    assert_eq!(error, "The SOCKS5 proxy refused the connection (code 5).");
}

#[tokio::test]
async fn socks4a_sends_the_name_instead_of_an_address() {
    let proxy = FakeProxy::start(|mut stream, log| async move {
        let mut collected = Vec::new();
        let mut zeros = 0;
        let mut one = [0u8; 1];
        while zeros < 2 {
            stream.read_exact(&mut one).await.unwrap();
            collected.push(one[0]);
            if collected.len() > 8 && one[0] == 0 {
                zeros += 1;
            }
        }
        log.lock().unwrap().extend_from_slice(&collected);
        stream.write_all(&[0, 0x5A, 0, 0, 0, 0, 0, 0]).await.unwrap();
        stream
    })
    .await;
    proxy.ask(ProxyType::Socks4a, Some("me"), None).await.unwrap();
    let mut expected = vec![4, 1, 0x1B, 0x39, 0, 0, 0, 1, b'm', b'e', 0];
    expected.extend_from_slice(b"tracker.example");
    expected.push(0);
    assert_eq!(proxy.handshake(), expected);
}

#[tokio::test]
async fn http_proxy_opens_a_tunnel_with_basic_credentials() {
    let proxy = FakeProxy::start(|mut stream, log| async move {
        read_head(&mut stream, &log).await;
        stream
            .write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")
            .await
            .unwrap();
        stream
    })
    .await;
    proxy.ask(ProxyType::Http, Some("u"), Some("pw")).await.unwrap();
    assert_eq!(
        latin1(&proxy.handshake()),
        "CONNECT tracker.example:6969 HTTP/1.1\r\nHost: tracker.example:6969\r\nProxy-Authorization: Basic dTpwdw==\r\n\r\n"
    );
    assert!(proxy.request().starts_with("GET /announce?a=%2D HTTP/1.1\r\n"));
}

#[tokio::test]
async fn a_refusing_http_proxy_is_explained() {
    let proxy = FakeProxy::start(|mut stream, log| async move {
        read_head(&mut stream, &log).await;
        stream
            .write_all(b"HTTP/1.1 407 Proxy Authentication Required\r\n\r\n")
            .await
            .unwrap();
        stream
    })
    .await;
    assert!(
        proxy
            .ask(ProxyType::Http, None, None)
            .await
            .unwrap_err()
            .contains("407")
    );
}

#[test]
fn a_proxy_needs_a_type_a_host_and_a_port() {
    let enabled = ProxySettings {
        kind: ProxyType::Socks5,
        host: "p".into(),
        port: 1080,
        ..ProxySettings::default()
    };
    assert!(enabled.is_enabled());
    assert!(
        !ProxySettings {
            port: 0,
            ..enabled.clone()
        }
        .is_enabled()
    );
    assert!(
        !ProxySettings {
            host: " ".into(),
            ..enabled.clone()
        }
        .is_enabled()
    );
    assert!(
        !ProxySettings {
            kind: ProxyType::None,
            ..enabled
        }
        .is_enabled()
    );
}
