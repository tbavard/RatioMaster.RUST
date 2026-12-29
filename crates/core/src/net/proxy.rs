//! Opens a TCP stream to a host, directly or through an HTTP (CONNECT), SOCKS4, SOCKS4a or SOCKS5 proxy.

use std::io;
use std::net::IpAddr;

use base64::Engine;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

use crate::tracker::TrackerError;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ProxyType {
    #[default]
    None,
    Http,
    Socks4,
    Socks4a,
    Socks5,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProxySettings {
    pub kind: ProxyType,
    pub host: String,
    pub port: i32,
    pub user_name: Option<String>,
    pub password: Option<String>,
}

impl ProxySettings {
    #[must_use]
    pub fn is_enabled(&self) -> bool {
        self.kind != ProxyType::None && !self.host.trim().is_empty() && (1..=65535).contains(&self.port)
    }
}

/// A connection failure: a socket error, or a refusal already worded for the user.
#[derive(Debug)]
pub enum ConnectError {
    Io(io::Error),
    Tracker(TrackerError),
}

impl From<io::Error> for ConnectError {
    fn from(error: io::Error) -> Self {
        ConnectError::Io(error)
    }
}

impl From<TrackerError> for ConnectError {
    fn from(error: TrackerError) -> Self {
        ConnectError::Tracker(error)
    }
}

fn refused(message: impl Into<String>) -> ConnectError {
    ConnectError::Tracker(TrackerError::new(message))
}

pub async fn connect(host: &str, port: u16, proxy: &ProxySettings) -> Result<TcpStream, ConnectError> {
    let direct = !proxy.is_enabled();
    let mut stream = if direct {
        TcpStream::connect((host, port)).await?
    } else {
        let proxy_port = u16::try_from(proxy.port).unwrap_or(0);
        TcpStream::connect((proxy.host.trim(), proxy_port)).await?
    };
    stream.set_nodelay(true)?;
    match if direct { ProxyType::None } else { proxy.kind } {
        ProxyType::None => {}
        ProxyType::Http => http_connect(&mut stream, host, port, proxy).await?,
        ProxyType::Socks4 => socks4(&mut stream, host, port, false, proxy).await?,
        ProxyType::Socks4a => socks4(&mut stream, host, port, true, proxy).await?,
        ProxyType::Socks5 => socks5(&mut stream, host, port, proxy).await?,
    }
    Ok(stream)
}

async fn http_connect(
    stream: &mut TcpStream,
    host: &str,
    port: u16,
    proxy: &ProxySettings,
) -> Result<(), ConnectError> {
    let target = if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    };
    let mut request = format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n");
    if let Some(user) = proxy.user_name.as_deref().filter(|u| !u.is_empty()) {
        let credentials = format!("{user}:{}", proxy.password.as_deref().unwrap_or(""));
        let encoded = base64::engine::general_purpose::STANDARD.encode(credentials.as_bytes());
        request.push_str(&format!("Proxy-Authorization: Basic {encoded}\r\n"));
    }
    request.push_str("\r\n");
    stream.write_all(request.as_bytes()).await?;

    // Read byte by byte so nothing after the proxy's answer is consumed.
    let mut answer = Vec::new();
    let mut one = [0u8; 1];
    while !answer.ends_with(b"\r\n\r\n") {
        if answer.len() > 16 * 1024 || stream.read(&mut one).await? == 0 {
            return Err(refused("The HTTP proxy closed the connection."));
        }
        answer.push(one[0]);
    }
    let text: String = answer.iter().map(|&b| char::from(b)).collect();
    let status_line = text.split('\n').next().unwrap_or("").trim().to_owned();
    let mut parts = status_line.splitn(3, ' ');
    let _ = parts.next();
    if parts.next() != Some("200") {
        return Err(refused(format!("The HTTP proxy refused the connection: {status_line}")));
    }
    Ok(())
}

async fn socks4(
    stream: &mut TcpStream,
    host: &str,
    port: u16,
    remote_dns: bool,
    proxy: &ProxySettings,
) -> Result<(), ConnectError> {
    let mut request = vec![4, 1];
    request.extend_from_slice(&port.to_be_bytes());
    if remote_dns {
        request.extend_from_slice(&[0, 0, 0, 1]);
    } else {
        let address = tokio::net::lookup_host((host, 0))
            .await?
            .find_map(|a| match a.ip() {
                IpAddr::V4(v4) => Some(v4),
                IpAddr::V6(_) => None,
            })
            .ok_or_else(|| refused(format!("{host} has no IPv4 address, which SOCKS4 needs.")))?;
        request.extend_from_slice(&address.octets());
    }
    request.extend_from_slice(proxy.user_name.as_deref().unwrap_or("").as_bytes());
    request.push(0);
    if remote_dns {
        request.extend_from_slice(host.as_bytes());
        request.push(0);
    }
    stream.write_all(&request).await?;
    let reply = read_exact(stream, 8).await?;
    if reply[1] != 0x5A {
        return Err(refused(format!(
            "The SOCKS4 proxy refused the connection (code {}).",
            reply[1]
        )));
    }
    Ok(())
}

async fn socks5(stream: &mut TcpStream, host: &str, port: u16, proxy: &ProxySettings) -> Result<(), ConnectError> {
    let user = proxy.user_name.as_deref().unwrap_or("");
    let with_password = !user.is_empty();
    stream
        .write_all(if with_password { &[5, 2, 0, 2] } else { &[5, 1, 0] })
        .await?;
    let method = read_exact(stream, 2).await?;
    if method[0] != 5 || method[1] == 0xFF {
        return Err(refused(
            "The SOCKS5 proxy accepts none of the offered authentication methods.",
        ));
    }
    if method[1] == 2 {
        let password = proxy.password.as_deref().unwrap_or("");
        let (Ok(user_length), Ok(password_length)) = (u8::try_from(user.len()), u8::try_from(password.len())) else {
            return Err(refused("The SOCKS5 user name or password is too long."));
        };
        let mut auth = vec![1, user_length];
        auth.extend_from_slice(user.as_bytes());
        auth.push(password_length);
        auth.extend_from_slice(password.as_bytes());
        stream.write_all(&auth).await?;
        if read_exact(stream, 2).await?[1] != 0 {
            return Err(refused("The SOCKS5 proxy rejected the user name or password."));
        }
    }

    // The proxy resolves the name itself, so DNS queries do not leave from this computer.
    let mut request = vec![5, 1, 0];
    match host.parse::<IpAddr>() {
        Ok(IpAddr::V4(address)) => {
            request.push(1);
            request.extend_from_slice(&address.octets());
        }
        Ok(IpAddr::V6(address)) => {
            request.push(4);
            request.extend_from_slice(&address.octets());
        }
        Err(_) => {
            let Ok(length) = u8::try_from(host.len()) else {
                return Err(refused("The tracker host name is too long for SOCKS5."));
            };
            request.push(3);
            request.push(length);
            request.extend_from_slice(host.as_bytes());
        }
    }
    request.extend_from_slice(&port.to_be_bytes());
    stream.write_all(&request).await?;

    let head = read_exact(stream, 4).await?;
    if head[1] != 0 {
        return Err(refused(format!(
            "The SOCKS5 proxy refused the connection (code {}).",
            head[1]
        )));
    }
    let address_length = match head[3] {
        1 => 4,
        4 => 16,
        3 => usize::from(read_exact(stream, 1).await?[0]),
        _ => return Err(refused("The SOCKS5 proxy sent an unknown address type.")),
    };
    read_exact(stream, address_length + 2).await?;
    Ok(())
}

async fn read_exact(stream: &mut TcpStream, count: usize) -> Result<Vec<u8>, ConnectError> {
    let mut buffer = vec![0u8; count];
    match stream.read_exact(&mut buffer).await {
        Ok(_) => Ok(buffer),
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => Err(refused("The proxy closed the connection.")),
        Err(error) => Err(error.into()),
    }
}
