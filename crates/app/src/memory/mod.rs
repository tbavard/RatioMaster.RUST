//! "Read from running client": finds the announce request of a running client in its memory and takes its identity.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod windows;

use ratiomaster_core::clients::ClientProfile;
use ratiomaster_core::clients::memory_scan::{self, ClientIdentityHint};

const CHUNK_SIZE: usize = 1 << 20;
const WINDOW_BEFORE: usize = 600;
const WINDOW_AFTER: usize = 2400;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MemoryReadResult {
    Found(ClientIdentityHint),
    Unsupported,
    ProcessNotRunning,
    AccessDenied { hint: Option<&'static str> },
    NotFound,
    NotAvailableOnThisSystem,
}

impl MemoryReadResult {
    #[must_use]
    pub fn describe(&self, client: &str) -> String {
        match self {
            MemoryReadResult::Found(_) => format!("Identity read from {client}."),
            MemoryReadResult::Unsupported => format!("{client} cannot be read from memory."),
            MemoryReadResult::ProcessNotRunning => format!("{client} is not running."),
            MemoryReadResult::AccessDenied { hint } => format!(
                "Access to {client} was denied. Try running RatioMaster.RUST with the same rights as the client.{}",
                hint.map(|h| format!(" {h}")).unwrap_or_default()
            ),
            MemoryReadResult::NotFound => {
                format!("No announce found in {client}. Make sure it is running and has at least one active torrent.")
            }
            MemoryReadResult::NotAvailableOnThisSystem => "Reading a running client is not available on macOS.".into(),
        }
    }
}

/// The memory of one process, as readable regions.
#[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]
pub(crate) trait ProcessMemory {
    fn regions(&mut self) -> Vec<(usize, usize)>;
    fn read(&mut self, address: usize, buffer: &mut [u8]) -> usize;
}

/// Scans every readable region in 1 MiB steps; reads overlap so a match across two steps is found.
#[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]
pub(crate) fn scan(memory: &mut dyn ProcessMemory, pattern: &[u8]) -> Option<ClientIdentityHint> {
    let mut buffer = vec![0u8; CHUNK_SIZE + pattern.len() + WINDOW_AFTER];
    for (base, size) in memory.regions() {
        let mut offset = 0;
        while offset < size {
            let wanted = (CHUNK_SIZE + pattern.len() + WINDOW_AFTER).min(size - offset);
            let read = memory.read(base + offset, &mut buffer[..wanted]);
            if read > 0
                && let Some(hint) = search(&buffer[..read], pattern)
            {
                return Some(hint);
            }
            offset += CHUNK_SIZE;
        }
    }
    None
}

/// Looks at the text around each occurrence of the pattern; the first one with a peer id wins.
#[must_use]
pub fn search(data: &[u8], pattern: &[u8]) -> Option<ClientIdentityHint> {
    if pattern.is_empty() || data.len() < pattern.len() {
        return None;
    }
    let mut start = 0;
    while let Some(position) = find(&data[start..], pattern) {
        let found = start + position;
        let window = &data[found.saturating_sub(WINDOW_BEFORE)..(found + WINDOW_AFTER).min(data.len())];
        if let Some(hint) = memory_scan::extract(window).filter(|h| h.peer_id.is_some()) {
            return Some(hint);
        }
        start = found + 1;
    }
    None
}

fn find(data: &[u8], pattern: &[u8]) -> Option<usize> {
    data.windows(pattern.len()).position(|window| window == pattern)
}

/// Reads the identity of the running client of this profile. Runs on a blocking thread.
pub async fn read(profile: &ClientProfile) -> MemoryReadResult {
    let (Some(process), Some(search)) = (profile.process_name.clone(), profile.search_string.clone()) else {
        return MemoryReadResult::Unsupported;
    };
    if !profile.parse || process.is_empty() || search.is_empty() {
        return MemoryReadResult::Unsupported;
    }
    tokio::task::spawn_blocking(move || read_blocking(&process, search.as_bytes()))
        .await
        .unwrap_or(MemoryReadResult::NotFound)
}

#[cfg(windows)]
fn read_blocking(process: &str, pattern: &[u8]) -> MemoryReadResult {
    windows::read(process, pattern)
}

#[cfg(target_os = "linux")]
fn read_blocking(process: &str, pattern: &[u8]) -> MemoryReadResult {
    linux::read(process, pattern)
}

#[cfg(not(any(windows, target_os = "linux")))]
fn read_blocking(_process: &str, _pattern: &[u8]) -> MemoryReadResult {
    MemoryReadResult::NotAvailableOnThisSystem
}

/// Whether "Read from running client" can work on this system at all.
#[must_use]
pub fn is_available() -> bool {
    cfg!(any(windows, target_os = "linux"))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fake(Vec<u8>);

    impl ProcessMemory for Fake {
        fn regions(&mut self) -> Vec<(usize, usize)> {
            vec![(0, self.0.len())]
        }

        fn read(&mut self, address: usize, buffer: &mut [u8]) -> usize {
            let end = (address + buffer.len()).min(self.0.len());
            let count = end - address;
            buffer[..count].copy_from_slice(&self.0[address..end]);
            count
        }
    }

    #[test]
    fn finds_an_announce_across_a_chunk_boundary() {
        let mut memory = vec![0u8; CHUNK_SIZE - 10];
        memory.extend_from_slice(
            b"GET /announce?info_hash=%AA&peer_id=-UT360S-abcdefghijkl&port=1234&key=ABCDEF12 HTTP/1.1",
        );
        memory.extend(vec![0u8; 4096]);
        let hint = scan(&mut Fake(memory), b"&peer_id=-UT360S-").unwrap();
        assert_eq!(hint.peer_id.as_deref(), Some("-UT360S-abcdefghijkl"));
        assert_eq!(hint.port, Some(1234));
        assert_eq!(hint.key.as_deref(), Some("ABCDEF12"));
    }

    #[test]
    fn ignores_a_match_without_peer_id() {
        assert!(search(b"xx&peer_id=-UT360S", b"&peer_id=-UT360S-").is_none());
    }

    #[test]
    fn describes_every_outcome() {
        assert_eq!(
            MemoryReadResult::ProcessNotRunning.describe("uTorrent 3.6.0"),
            "uTorrent 3.6.0 is not running."
        );
        assert!(
            MemoryReadResult::AccessDenied { hint: None }
                .describe("x")
                .starts_with("Access to x was denied.")
        );
    }
}
