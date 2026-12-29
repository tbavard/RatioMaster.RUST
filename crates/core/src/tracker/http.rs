//! HTTP(S) tracker transport that writes the request itself, byte for byte as the emulated client would:
//! the request target keeps the escaping chosen by the profile, and the header lines are sent in the
//! profile's order with nothing added. A generic HTTP client can do neither.

use std::io::{self, Read};
use std::time::Duration;

use rustls::pki_types::ServerName;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio_rustls::TlsConnector;

use super::{TrackerClient, TrackerError, TrackerFuture, tls};
use crate::bencode::{self, BDict};
use crate::clients::ClientProfile;
use crate::net::proxy::{self, ConnectError, ProxySettings};
use crate::tracker_url::TrackerUrl;

const MAX_HEADER_BYTES: usize = 64 * 1024;
const MAX_BODY_BYTES: usize = 4 * 1024 * 1024;
const MAX_DECODED_BYTES: usize = 8 * 1024 * 1024;
const MAX_REDIRECTS: usize = 5;

pub struct HttpTrackerClient {
    proxy: ProxySettings,
    accept_invalid_certificates: bool,
    timeout: Duration,
}

impl HttpTrackerClient {
    #[must_use]
    pub fn new(proxy: ProxySettings, accept_invalid_certificates: bool) -> Self {
        Self {
            proxy,
            accept_invalid_certificates,
            timeout: Duration::from_secs(60),
        }
    }

    #[must_use]
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    async fn request_async(&self, url: &TrackerUrl, profile: &ClientProfile) -> Result<BDict, TrackerError> {
        match tokio::time::timeout(self.timeout, self.run(url, profile)).await {
            Err(_) => Err(TrackerError::new("The tracker did not answer in time.")),
            Ok(Err(ConnectError::Io(error))) => Err(TrackerError(format!(
                "Could not reach the tracker: {}",
                io_message(&error)
            ))),
            Ok(Err(ConnectError::Tracker(error))) => Err(error),
            Ok(Ok(reply)) => Ok(reply),
        }
    }

    async fn run(&self, url: &TrackerUrl, profile: &ClientProfile) -> Result<BDict, ConnectError> {
        let mut current = url.clone();
        let mut redirects = 0;
        loop {
            let response = self.exchange(&current, profile).await?;
            if matches!(response.status, 301 | 302 | 303 | 307 | 308)
                && let Some(location) = response.header("Location").filter(|l| !l.is_empty())
            {
                if redirects >= MAX_REDIRECTS {
                    return Err(failure("The tracker redirected too many times."));
                }
                current = redirect(&current, location)?;
                redirects += 1;
                continue;
            }
            let body = decode(&response)?;
            if body.is_empty() {
                return Err(failure(format!(
                    "The tracker answered {} with an empty body.",
                    response.status
                )));
            }
            return bencode::parse_dict(&body).map_err(|_| {
                failure(format!(
                    "The tracker answered {} with something RatioMaster cannot read.",
                    response.status
                ))
            });
        }
    }

    async fn exchange(&self, url: &TrackerUrl, profile: &ClientProfile) -> Result<Response, ConnectError> {
        let scheme = url.scheme();
        if scheme != "http" && scheme != "https" {
            return Err(failure(format!("'{scheme}' is not an HTTP tracker address.")));
        }
        let port = url.port().unwrap_or(if scheme == "https" { 443 } else { 80 });
        let stream = proxy::connect(&url.dns_host(), port, &self.proxy).await?;
        let request = build_request(url, profile);
        if scheme == "https" {
            let config = tls::client_config(self.accept_invalid_certificates).map_err(failure)?;
            let name = ServerName::try_from(url.dns_host()).map_err(|e| failure(e.to_string()))?;
            let mut stream = TlsConnector::from(config).connect(name, stream).await?;
            send_and_read(&mut stream, &request).await
        } else {
            let mut stream = stream;
            send_and_read(&mut stream, &request).await
        }
    }
}

impl TrackerClient for HttpTrackerClient {
    fn request<'a>(&'a self, url: &'a TrackerUrl, profile: &'a ClientProfile) -> TrackerFuture<'a> {
        Box::pin(self.request_async(url, profile))
    }
}

async fn send_and_read<S: AsyncRead + AsyncWrite + Unpin>(
    stream: &mut S,
    request: &[u8],
) -> Result<Response, ConnectError> {
    stream.write_all(request).await?;
    stream.flush().await?;
    ResponseReader::new(stream).read().await
}

fn failure(message: impl Into<String>) -> ConnectError {
    ConnectError::Tracker(TrackerError::new(message))
}

/// The OS message without Rust's " (os error N)" suffix.
#[must_use]
pub fn io_message(error: &io::Error) -> String {
    let text = error.to_string();
    match text.rfind(" (os error ") {
        Some(index) if text.ends_with(')') => text[..index].to_owned(),
        _ => text,
    }
}

fn redirect(current: &TrackerUrl, location: &str) -> Result<TrackerUrl, ConnectError> {
    let next = current
        .join(location)
        .ok_or_else(|| failure(format!("The tracker redirected to an unsupported address: {location}")))?;
    if next.scheme() == "http" || next.scheme() == "https" {
        Ok(next)
    } else {
        Err(failure(format!(
            "The tracker redirected to an unsupported address: {location}"
        )))
    }
}

/// The request exactly as it goes on the wire.
#[must_use]
pub fn build_request(url: &TrackerUrl, profile: &ClientProfile) -> Vec<u8> {
    let host = host_header(url, profile.host_port);
    let mut text = format!("GET {} {}\r\n", request_target(url.as_str()), profile.http_protocol);
    for line in profile
        .headers
        .split("\r\n")
        .flat_map(|part| part.split('\n'))
        .filter(|l| !l.is_empty())
    {
        text.push_str(&line.replace("{host}", &host));
        text.push_str("\r\n");
    }
    text.push_str("\r\n");
    text.chars()
        .map(|c| u8::try_from(u32::from(c)).unwrap_or(b'?'))
        .collect()
}

/// The path and query as they were written; only control and non-ASCII characters are escaped.
#[must_use]
pub fn request_target(original: &str) -> String {
    let Some(scheme) = original.find("://") else {
        return "/".into();
    };
    let Some(start) = original[scheme + 3..].find(['/', '?', '#']).map(|i| i + scheme + 3) else {
        return "/".into();
    };
    let end = original[start..].find('#').map_or(original.len(), |i| i + start);
    let mut target = original[start..end].to_owned();
    if !target.starts_with('/') {
        target.insert(0, '/');
    }
    if !target.chars().any(|c| c <= ' ' || c >= '\x7f') {
        return target;
    }
    let mut escaped = String::with_capacity(target.len() + 16);
    for byte in target.bytes() {
        if byte <= 0x20 || byte >= 0x7f {
            escaped.push_str(&format!("%{byte:02X}"));
        } else {
            escaped.push(char::from(byte));
        }
    }
    escaped
}

/// The host, with the port when it is not the default one, unless the client writes the bare host (BitComet).
#[must_use]
pub fn host_header(url: &TrackerUrl, with_port: bool) -> String {
    match url.port() {
        Some(port) if with_port && !url.is_default_port() => format!("{}:{port}", url.host()),
        _ => url.host(),
    }
}

fn decode(response: &Response) -> Result<Vec<u8>, ConnectError> {
    let encoding = response
        .header("Content-Encoding")
        .map(|e| e.trim().to_lowercase())
        .unwrap_or_default();
    if response.body.is_empty() || encoding.is_empty() || encoding == "identity" {
        return Ok(response.body.clone());
    }
    let body = response.body.as_slice();
    let decoded = match encoding.as_str() {
        "gzip" | "x-gzip" => inflate(flate2::read::MultiGzDecoder::new(body)),
        "deflate" => match inflate(flate2::read::ZlibDecoder::new(body)) {
            Err(Inflate::Corrupt) => inflate(flate2::read::DeflateDecoder::new(body)),
            other => other,
        },
        "br" => inflate(brotli_decompressor::Decompressor::new(body, 4096)),
        "zstd" => match ruzstd::decoding::StreamingDecoder::new(body) {
            Ok(decoder) => inflate(decoder),
            Err(_) => Err(Inflate::Corrupt),
        },
        other => return Err(failure(format!("Unsupported content encoding '{other}'."))),
    };
    match decoded {
        Ok(bytes) => Ok(bytes),
        Err(Inflate::TooLarge) => Err(failure("The tracker answer is too large.")),
        Err(Inflate::Corrupt) => Err(failure("The tracker reply could not be decompressed.")),
    }
}

enum Inflate {
    TooLarge,
    Corrupt,
}

fn inflate(mut decoder: impl Read) -> Result<Vec<u8>, Inflate> {
    let mut output = Vec::new();
    let mut buffer = [0u8; 16384];
    loop {
        let read = decoder.read(&mut buffer).map_err(|_| Inflate::Corrupt)?;
        if read == 0 {
            return Ok(output);
        }
        if output.len() + read > MAX_DECODED_BYTES {
            return Err(Inflate::TooLarge);
        }
        output.extend_from_slice(&buffer[..read]);
    }
}

struct Response {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Response {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .rev()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

/// Reads one HTTP/1.x response: status line, headers, then a body delimited by chunks, a length or the end of the stream.
struct ResponseReader<'a, S> {
    stream: &'a mut S,
    buffer: Box<[u8; 16384]>,
    start: usize,
    end: usize,
}

impl<'a, S: AsyncRead + Unpin> ResponseReader<'a, S> {
    fn new(stream: &'a mut S) -> Self {
        Self {
            stream,
            buffer: Box::new([0; 16384]),
            start: 0,
            end: 0,
        }
    }

    async fn read(&mut self) -> Result<Response, ConnectError> {
        loop {
            let status_line = self
                .read_line()
                .await?
                .ok_or_else(|| failure("The tracker closed the connection without answering."))?;
            let parts: Vec<&str> = status_line.split(' ').filter(|p| !p.is_empty()).take(3).collect();
            let status = match parts.as_slice() {
                [version, status, ..] if version.starts_with("HTTP/") && status.bytes().all(|b| b.is_ascii_digit()) => {
                    status.parse::<u16>().ok()
                }
                _ => None,
            }
            .ok_or_else(|| failure("The tracker did not answer with HTTP."))?;
            let headers = self.read_headers().await?;
            if (100..200).contains(&status) {
                continue;
            }
            let mut response = Response {
                status,
                headers,
                body: Vec::new(),
            };
            if status == 204 || status == 304 {
                return Ok(response);
            }
            let chunked = response
                .header("Transfer-Encoding")
                .is_some_and(|v| v.to_lowercase().contains("chunked"));
            let length = response
                .header("Content-Length")
                .filter(|v| !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()))
                .and_then(|v| v.parse::<u64>().ok());
            response.body = if chunked {
                self.read_chunked().await?
            } else if let Some(length) = length {
                self.read_exact(length).await?
            } else {
                self.read_to_end().await?
            };
            return Ok(response);
        }
    }

    async fn read_headers(&mut self) -> Result<Vec<(String, String)>, ConnectError> {
        let mut headers = Vec::new();
        let mut total = 0;
        while let Some(line) = self.read_line().await?.filter(|l| !l.is_empty()) {
            total += line.len();
            if total > MAX_HEADER_BYTES {
                return Err(failure("The tracker answer is too large."));
            }
            if let Some(colon) = line.find(':').filter(|&c| c > 0) {
                headers.push((line[..colon].trim().to_owned(), line[colon + 1..].trim().to_owned()));
            }
        }
        Ok(headers)
    }

    async fn read_chunked(&mut self) -> Result<Vec<u8>, ConnectError> {
        let mut body = Vec::new();
        loop {
            let size_line = self
                .read_line()
                .await?
                .ok_or_else(|| failure("The tracker answer was cut off."))?;
            let size_text = size_line.split(';').next().unwrap_or("").trim();
            let size = (!size_text.is_empty() && size_text.bytes().all(|b| b.is_ascii_hexdigit()))
                .then(|| u64::from_str_radix(size_text, 16).ok())
                .flatten()
                .ok_or_else(|| failure("The tracker sent a malformed chunked answer."))?;
            if size == 0 {
                self.read_headers().await?;
                return Ok(body);
            }
            if body.len() as u64 + size > MAX_BODY_BYTES as u64 {
                return Err(failure("The tracker answer is too large."));
            }
            body.extend(self.read_exact(size).await?);
            self.read_line().await?;
        }
    }

    async fn read_exact(&mut self, length: u64) -> Result<Vec<u8>, ConnectError> {
        if length > MAX_BODY_BYTES as u64 {
            return Err(failure("The tracker answer is too large."));
        }
        let length = usize::try_from(length).unwrap_or(usize::MAX);
        let mut result = Vec::with_capacity(length);
        while result.len() < length {
            if self.start == self.end && !self.fill().await? {
                return Err(failure("The tracker answer was cut off."));
            }
            let count = (length - result.len()).min(self.end - self.start);
            result.extend_from_slice(&self.buffer[self.start..self.start + count]);
            self.start += count;
        }
        Ok(result)
    }

    async fn read_to_end(&mut self) -> Result<Vec<u8>, ConnectError> {
        let mut body = Vec::new();
        loop {
            if body.len() + (self.end - self.start) > MAX_BODY_BYTES {
                return Err(failure("The tracker answer is too large."));
            }
            body.extend_from_slice(&self.buffer[self.start..self.end]);
            self.start = self.end;
            if !self.fill().await? {
                return Ok(body);
            }
        }
    }

    /// One line without its CR LF, or `None` at the end of the stream.
    async fn read_line(&mut self) -> Result<Option<String>, ConnectError> {
        let mut line: Vec<u8> = Vec::new();
        loop {
            if self.start == self.end && !self.fill().await? {
                return Ok(if line.is_empty() { None } else { Some(latin1(&line)) });
            }
            let window = &self.buffer[self.start..self.end];
            let newline = window.iter().position(|&b| b == b'\n');
            let stop = newline.unwrap_or(window.len());
            line.extend_from_slice(&window[..stop]);
            if line.len() > MAX_HEADER_BYTES {
                return Err(failure("The tracker answer is too large."));
            }
            self.start += newline.map_or(stop, |n| n + 1);
            if newline.is_some() {
                if line.last() == Some(&b'\r') {
                    line.pop();
                }
                return Ok(Some(latin1(&line)));
            }
        }
    }

    async fn fill(&mut self) -> Result<bool, ConnectError> {
        self.start = 0;
        self.end = match self.stream.read(&mut self.buffer[..]).await {
            Ok(read) => read,
            // A server that closes without TLS close_notify still ends the body.
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => 0,
            Err(error) => return Err(error.into()),
        };
        Ok(self.end > 0)
    }
}

fn latin1(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| char::from(b)).collect()
}
