//! UDP tracker transport (BEP 15). It takes the same announce and scrape addresses as the HTTP transport,
//! reads their parameters, talks the binary protocol and answers with the dictionary an HTTP tracker would send.

use std::collections::HashMap;
use std::io;
use std::time::Duration;

use rand::RngExt;
use sha1::{Digest, Sha1};
use tokio::net::UdpSocket;

use super::http::io_message;
use super::{TrackerClient, TrackerError, TrackerFuture};
use crate::bencode::{BDict, BValue};
use crate::clients::ClientProfile;
use crate::percent;
use crate::tracker_url::TrackerUrl;

const PROTOCOL_ID: i64 = 0x0417_2710_1980;
const ACTION_CONNECT: i32 = 0;
const ACTION_ANNOUNCE: i32 = 1;
const ACTION_SCRAPE: i32 = 2;
const ACTION_ERROR: i32 = 3;
const MAX_PACKET_BYTES: usize = 4096;

pub struct UdpTrackerClient {
    timeouts: Vec<Duration>,
}

impl Default for UdpTrackerClient {
    fn default() -> Self {
        Self {
            timeouts: vec![Duration::from_secs(5), Duration::from_secs(10), Duration::from_secs(20)],
        }
    }
}

enum Failure {
    Io(io::Error),
    Tracker(TrackerError),
}

impl From<io::Error> for Failure {
    fn from(error: io::Error) -> Self {
        Failure::Io(error)
    }
}

impl From<TrackerError> for Failure {
    fn from(error: TrackerError) -> Self {
        Failure::Tracker(error)
    }
}

impl UdpTrackerClient {
    #[must_use]
    pub fn with_timeouts(timeouts: Vec<Duration>) -> Self {
        if timeouts.is_empty() {
            Self::default()
        } else {
            Self { timeouts }
        }
    }

    async fn request_async(&self, url: &TrackerUrl) -> Result<BDict, TrackerError> {
        let query = parse_query(url.as_str());
        let info_hash = bytes(&query, "info_hash", 20)?;
        let is_scrape = url.path().to_ascii_lowercase().ends_with("/scrape");
        let peer_id = if is_scrape {
            Vec::new()
        } else {
            bytes(&query, "peer_id", 20)?
        };
        let host = url.dns_host();
        let port = url.port().filter(|&p| p > 0).unwrap_or(80);
        let run = async {
            let bind = if host.contains(':') { "[::]:0" } else { "0.0.0.0:0" };
            let socket = UdpSocket::bind(bind).await?;
            socket.connect((host.as_str(), port)).await?;
            let connection = self.connect(&socket).await?;
            if is_scrape {
                self.scrape(&socket, &connection, &info_hash).await
            } else {
                self.announce(&socket, &connection, &info_hash, &peer_id, &query).await
            }
        };
        match run.await {
            Ok(reply) => Ok(reply),
            Err(Failure::Tracker(error)) => Err(error),
            Err(Failure::Io(error)) => Err(TrackerError(format!(
                "Cannot reach the UDP tracker {}: {}",
                url.host(),
                io_message(&error)
            ))),
        }
    }

    async fn connect(&self, socket: &UdpSocket) -> Result<[u8; 8], Failure> {
        let mut request = Vec::with_capacity(16);
        request.extend_from_slice(&PROTOCOL_ID.to_be_bytes());
        request.extend_from_slice(&ACTION_CONNECT.to_be_bytes());
        let transaction = new_transaction();
        request.extend_from_slice(&transaction.to_be_bytes());
        let reply = self.exchange(socket, &request, ACTION_CONNECT, transaction, 16).await?;
        if is_error(&reply) {
            return Err(TrackerError(error_text(&reply)).into());
        }
        let mut connection = [0u8; 8];
        connection.copy_from_slice(&reply[8..16]);
        Ok(connection)
    }

    async fn announce(
        &self,
        socket: &UdpSocket,
        connection: &[u8; 8],
        info_hash: &[u8],
        peer_id: &[u8],
        query: &HashMap<String, String>,
    ) -> Result<BDict, Failure> {
        let transaction = new_transaction();
        let mut request = Vec::with_capacity(98);
        request.extend_from_slice(connection);
        request.extend_from_slice(&ACTION_ANNOUNCE.to_be_bytes());
        request.extend_from_slice(&transaction.to_be_bytes());
        request.extend_from_slice(info_hash);
        request.extend_from_slice(peer_id);
        request.extend_from_slice(&number(query, "downloaded").to_be_bytes());
        request.extend_from_slice(&number(query, "left").to_be_bytes());
        request.extend_from_slice(&number(query, "uploaded").to_be_bytes());
        let event: i32 = match query.get("event").map(String::as_str) {
            Some("completed") => 1,
            Some("started") => 2,
            Some("stopped") => 3,
            _ => 0,
        };
        request.extend_from_slice(&event.to_be_bytes());
        request.extend_from_slice(&0i32.to_be_bytes());
        request.extend_from_slice(&key(query.get("key").map(String::as_str)).to_be_bytes());
        let num_want = query.get("numwant").and_then(|v| v.parse::<i32>().ok()).unwrap_or(-1);
        request.extend_from_slice(&num_want.to_be_bytes());
        let port = u16::try_from(number(query, "port").clamp(0, 65535)).unwrap_or(0);
        request.extend_from_slice(&port.to_be_bytes());

        let reply = self
            .exchange(socket, &request, ACTION_ANNOUNCE, transaction, 20)
            .await?;
        if is_error(&reply) {
            return Ok(failure_dict(&reply));
        }
        let peers = &reply[20..];
        let ipv4 = peers.len() % 6 == 0;
        let compact = if ipv4 { peers } else { &peers[..peers.len() / 18 * 18] };
        Ok(BDict::new()
            .with("interval", i64::from(read_i32(&reply, 8)))
            .with("incomplete", i64::from(read_i32(&reply, 12)))
            .with("complete", i64::from(read_i32(&reply, 16)))
            .with(if ipv4 { "peers" } else { "peers6" }, compact.to_vec()))
    }

    async fn scrape(&self, socket: &UdpSocket, connection: &[u8; 8], info_hash: &[u8]) -> Result<BDict, Failure> {
        let transaction = new_transaction();
        let mut request = Vec::with_capacity(36);
        request.extend_from_slice(connection);
        request.extend_from_slice(&ACTION_SCRAPE.to_be_bytes());
        request.extend_from_slice(&transaction.to_be_bytes());
        request.extend_from_slice(info_hash);
        let reply = self.exchange(socket, &request, ACTION_SCRAPE, transaction, 20).await?;
        if is_error(&reply) {
            return Ok(failure_dict(&reply));
        }
        let entry = BDict::new()
            .with("complete", i64::from(read_i32(&reply, 8)))
            .with("downloaded", i64::from(read_i32(&reply, 12)))
            .with("incomplete", i64::from(read_i32(&reply, 16)));
        Ok(BDict::new().with("files", BDict::new().with(info_hash.to_vec(), entry)))
    }

    /// Sends the request, retrying with longer waits, and returns the first valid answer to this transaction.
    async fn exchange(
        &self,
        socket: &UdpSocket,
        request: &[u8],
        action: i32,
        transaction: i32,
        minimum_length: usize,
    ) -> Result<Vec<u8>, Failure> {
        let mut packet = vec![0u8; MAX_PACKET_BYTES + 1];
        for &timeout in &self.timeouts {
            socket.send(request).await?;
            let wait = async {
                loop {
                    let length = socket.recv(&mut packet).await?;
                    if !(8..=MAX_PACKET_BYTES).contains(&length) || read_i32(&packet, 4) != transaction {
                        continue;
                    }
                    let received = read_i32(&packet, 0);
                    if received == ACTION_ERROR || (received == action && length >= minimum_length) {
                        return Ok::<_, io::Error>(packet[..length].to_vec());
                    }
                }
            };
            if let Ok(result) = tokio::time::timeout(timeout, wait).await {
                return Ok(result?);
            }
        }
        Err(TrackerError::new("The UDP tracker did not answer.").into())
    }
}

impl TrackerClient for UdpTrackerClient {
    fn request<'a>(&'a self, url: &'a TrackerUrl, _profile: &'a ClientProfile) -> TrackerFuture<'a> {
        Box::pin(self.request_async(url))
    }
}

fn new_transaction() -> i32 {
    rand::rng().random_range(0..i32::MAX)
}

fn read_i32(data: &[u8], offset: usize) -> i32 {
    i32::from_be_bytes([data[offset], data[offset + 1], data[offset + 2], data[offset + 3]])
}

fn is_error(packet: &[u8]) -> bool {
    read_i32(packet, 0) == ACTION_ERROR
}

fn error_text(packet: &[u8]) -> String {
    String::from_utf8_lossy(&packet[8..]).into_owned()
}

fn failure_dict(packet: &[u8]) -> BDict {
    BDict::new().with("failure reason", BValue::from(error_text(packet)))
}

fn parse_query(url: &str) -> HashMap<String, String> {
    let without_fragment = url.split('#').next().unwrap_or("");
    let query = without_fragment.split_once('?').map_or("", |(_, q)| q);
    let mut values = HashMap::new();
    for pair in query.split('&').filter(|p| !p.is_empty()) {
        if let Some(separator) = pair.find('=').filter(|&s| s > 0) {
            values.insert(pair[..separator].to_owned(), pair[separator + 1..].to_owned());
        }
    }
    values
}

fn bytes(query: &HashMap<String, String>, name: &str, length: usize) -> Result<Vec<u8>, TrackerError> {
    let encoded = query
        .get(name)
        .ok_or_else(|| TrackerError(format!("The announce has no {name}.")))?;
    let decoded = percent::decode(encoded);
    if decoded.len() == length {
        Ok(decoded)
    } else {
        Err(TrackerError(format!(
            "The {name} of this client cannot be sent to a UDP tracker."
        )))
    }
}

fn number(query: &HashMap<String, String>, name: &str) -> i64 {
    query
        .get(name)
        .and_then(|v| v.parse::<i64>().ok())
        .map_or(0, |v| v.max(0))
}

/// UDP keys are 32 bits: the key of the emulated client when it is hexadecimal, a stable hash of it otherwise.
fn key(key: Option<&str>) -> i32 {
    let Some(key) = key.filter(|k| !k.is_empty()) else {
        return 0;
    };
    if key.len() <= 8
        && key.bytes().all(|b| b.is_ascii_hexdigit())
        && let Ok(hex) = u32::from_str_radix(key, 16)
    {
        return i32::from_be_bytes(hex.to_be_bytes());
    }
    let hash = Sha1::digest(key.as_bytes());
    read_i32(&hash, 0)
}
