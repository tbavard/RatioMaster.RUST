//! Reading .torrent files.

use std::path::Path;

use sha1::{Digest, Sha1};

use crate::bencode::{self, BDict, BValue};
use crate::tracker_url::TrackerUrl;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TorrentFile {
    pub path: String,
    pub length: i64,
}

#[derive(Debug, Clone)]
pub struct TorrentMetadata {
    pub name: String,
    pub trackers: Vec<TrackerUrl>,
    /// SHA-1 of the bencoded info dictionary, exactly as it appears in the file.
    pub info_hash: [u8; 20],
    pub total_length: i64,
    pub piece_length: i64,
    pub piece_count: usize,
    pub is_private: bool,
    pub comment: Option<String>,
    pub created_by: Option<String>,
    pub files: Vec<TorrentFile>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct TorrentError(pub String);

fn fail<T>(message: &str) -> Result<T, TorrentError> {
    Err(TorrentError(message.to_owned()))
}

impl TorrentMetadata {
    pub fn load(path: &Path) -> Result<Self, TorrentError> {
        let data = std::fs::read(path).map_err(|e| TorrentError(e.to_string()))?;
        Self::parse(&data)
    }

    pub fn parse(data: &[u8]) -> Result<Self, TorrentError> {
        let root =
            bencode::parse_dict(data).map_err(|e| TorrentError(format!("The file is not a valid torrent: {e}")))?;
        let Some(info) = root.get_dict("info") else {
            return fail("The torrent has no 'info' dictionary.");
        };
        let (trackers, listed) = read_trackers(&root);
        if trackers.is_empty() {
            return fail(if listed {
                "The torrent only lists trackers that are not supported. Only HTTP, HTTPS and UDP trackers can be used."
            } else {
                "The torrent does not declare any tracker."
            });
        }
        let Some(pieces) = info.get_bytes("pieces") else {
            return fail("The torrent has no piece hashes (BitTorrent v2-only torrents are not supported).");
        };
        if pieces.len() % 20 != 0 {
            return fail("The piece hashes are damaged.");
        }
        let name = info
            .get_str("name.utf-8")
            .or_else(|| info.get_str("name"))
            .unwrap_or_default();
        let files = read_files(info, &name)?;
        let total = files
            .iter()
            .try_fold(0i64, |sum, file| sum.checked_add(file.length))
            .ok_or_else(|| TorrentError("The torrent describes an impossible total size.".into()))?;
        Ok(Self {
            name,
            trackers,
            info_hash: Sha1::digest(info.raw()).into(),
            total_length: total,
            piece_length: info.get_int("piece length").unwrap_or(0),
            piece_count: pieces.len() / 20,
            is_private: info.get_int("private") == Some(1),
            comment: root.get_str("comment"),
            created_by: root.get_str("created by"),
            files,
        })
    }

    #[must_use]
    pub fn announce(&self) -> &TrackerUrl {
        &self.trackers[0]
    }

    /// The info hash as upper-case hex, as used for file names.
    #[must_use]
    pub fn info_hash_hex(&self) -> String {
        hex::encode_upper(self.info_hash)
    }
}

fn read_trackers(root: &BDict) -> (Vec<TrackerUrl>, bool) {
    let mut candidates = Vec::new();
    if let Some(announce) = root.get_str("announce").filter(|a| !a.is_empty()) {
        candidates.push(announce);
    }
    if let Some(tiers) = root.get_list("announce-list") {
        for tier in tiers {
            if let BValue::List(urls) = tier {
                for url in urls {
                    if let BValue::String(bytes) = url {
                        candidates.push(String::from_utf8_lossy(bytes).into_owned());
                    }
                }
            }
        }
    }
    let listed = !candidates.is_empty();
    let mut trackers: Vec<TrackerUrl> = Vec::new();
    let mut seen = Vec::new();
    for candidate in candidates {
        let Some(url) = TrackerUrl::parse(&candidate) else {
            continue;
        };
        if !matches!(url.scheme(), "http" | "https" | "udp") {
            continue;
        }
        let key = url.identity_key();
        if !seen.contains(&key) {
            seen.push(key);
            trackers.push(url);
        }
    }
    (trackers, listed)
}

fn read_files(info: &BDict, name: &str) -> Result<Vec<TorrentFile>, TorrentError> {
    if let Some(length) = info.get_int("length") {
        if length < 0 {
            return fail("The torrent has a negative length.");
        }
        return Ok(vec![TorrentFile {
            path: name.to_owned(),
            length,
        }]);
    }
    let Some(list) = info.get_list("files") else {
        return fail("The torrent describes neither a single file nor a file list.");
    };
    let mut files = Vec::new();
    for entry in list.iter().filter_map(BValue::as_dict) {
        let Some(length) = entry.get_int("length") else {
            return fail("A file entry has no length.");
        };
        if length < 0 {
            return fail("A file entry has a negative length.");
        }
        let Some(parts) = entry.get_list("path.utf-8").or_else(|| entry.get_list("path")) else {
            return fail("A file entry has no path.");
        };
        let path = parts
            .iter()
            .filter_map(|part| match part {
                BValue::String(bytes) => Some(String::from_utf8_lossy(bytes).into_owned()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("/");
        files.push(TorrentFile { path, length });
    }
    Ok(files)
}
