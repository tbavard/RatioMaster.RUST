//! Tracker replies.

use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::time::Duration;

use super::TrackerError;
use crate::bencode::{BDict, BValue};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeerEndpoint {
    pub address: IpAddr,
    pub port: u16,
}

impl fmt::Display for PeerEndpoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.address {
            IpAddr::V6(address) => write!(f, "[{address}]:{}", self.port),
            IpAddr::V4(address) => write!(f, "{address}:{}", self.port),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AnnounceResponse {
    pub failure_reason: Option<String>,
    pub warning_message: Option<String>,
    pub interval: Option<i32>,
    pub min_interval: Option<i32>,
    pub seeders: Option<i32>,
    pub leechers: Option<i32>,
    pub peers: Vec<PeerEndpoint>,
    pub tracker_id: Option<Vec<u8>>,
    pub retry_in: Option<Duration>,
    pub retry_never: bool,
}

impl AnnounceResponse {
    #[must_use]
    pub fn is_failure(&self) -> bool {
        self.failure_reason.is_some()
    }

    #[must_use]
    pub fn parse(reply: &BDict) -> Self {
        if let Some(failure) = reply.get_str("failure reason").filter(|f| !f.is_empty()) {
            // BEP 31: a refusal may say when to come back, or that it is no use.
            let retry_never = reply
                .get_bytes("retry in")
                .is_some_and(|text| text.eq_ignore_ascii_case(b"never"));
            let retry_in = reply
                .get_int("retry in")
                .filter(|&minutes| minutes > 0)
                .map(|minutes| Duration::from_secs(u64::try_from(minutes.min(24 * 60)).unwrap_or(0) * 60));
            return Self {
                failure_reason: Some(failure),
                interval: to_int(reply.get_int("interval")),
                min_interval: to_int(reply.get_int("min interval")),
                retry_in,
                retry_never,
                ..Self::default()
            };
        }
        let mut peers = Vec::new();
        match reply.get("peers") {
            Some(BValue::String(compact)) => peers.extend(parse_compact_peers(compact, 4)),
            Some(BValue::List(list)) => peers.extend(parse_peer_dicts(list)),
            _ => {}
        }
        if let Some(compact) = reply.get_bytes("peers6") {
            peers.extend(parse_compact_peers(compact, 16));
        }
        Self {
            failure_reason: None,
            warning_message: reply.get_str("warning message"),
            interval: to_int(reply.get_int("interval")),
            min_interval: to_int(reply.get_int("min interval")),
            seeders: to_int(reply.get_int("complete")),
            leechers: to_int(reply.get_int("incomplete")),
            peers,
            tracker_id: reply
                .get_bytes("tracker id")
                .filter(|id| !id.is_empty())
                .map(<[u8]>::to_vec),
            retry_in: None,
            retry_never: false,
        }
    }
}

/// Compact format: addresses of `address_length` bytes, each followed by a big-endian port.
#[must_use]
pub fn parse_compact_peers(data: &[u8], address_length: usize) -> Vec<PeerEndpoint> {
    data.chunks_exact(address_length + 2)
        .map(|chunk| {
            let address = if address_length == 4 {
                IpAddr::V4(Ipv4Addr::new(chunk[0], chunk[1], chunk[2], chunk[3]))
            } else {
                let mut octets = [0u8; 16];
                octets.copy_from_slice(&chunk[..16]);
                IpAddr::V6(Ipv6Addr::from(octets))
            };
            let port = u16::from_be_bytes([chunk[address_length], chunk[address_length + 1]]);
            PeerEndpoint { address, port }
        })
        .collect()
}

fn parse_peer_dicts(list: &[BValue]) -> Vec<PeerEndpoint> {
    list.iter()
        .filter_map(BValue::as_dict)
        .filter_map(|entry| {
            let address: IpAddr = entry.get_str("ip")?.parse().ok()?;
            let port = entry.get_int("port")?;
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            Some(PeerEndpoint {
                address,
                port: port as u16,
            })
        })
        .collect()
}

fn to_int(value: Option<i64>) -> Option<i32> {
    value.map(|v| i32::try_from(v.clamp(i64::from(i32::MIN), i64::from(i32::MAX))).unwrap_or(0))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScrapeResponse {
    pub seeders: i32,
    pub leechers: i32,
    pub downloaded: i32,
}

impl ScrapeResponse {
    pub fn parse(reply: &BDict, info_hash: &[u8]) -> Result<Self, TrackerError> {
        if let Some(failure) = reply.get_str("failure reason").filter(|f| !f.is_empty()) {
            return Err(TrackerError(failure));
        }
        let files = reply
            .get_dict("files")
            .ok_or_else(|| TrackerError("The scrape reply has no 'files' dictionary.".into()))?;
        let entry = files
            .get_dict(info_hash)
            .ok_or_else(|| TrackerError("The tracker returned no scrape data for this torrent.".into()))?;
        #[allow(clippy::cast_possible_truncation)]
        let field = |name: &str| entry.get_int(name).unwrap_or(0) as i32;
        Ok(Self {
            seeders: field("complete"),
            leechers: field("incomplete"),
            downloaded: field("downloaded"),
        })
    }
}
