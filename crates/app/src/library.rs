//! The added torrents: a private copy of every .torrent file plus torrents.json with the options of each one.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use ratiomaster_core::engine::StopKind;
use ratiomaster_core::percent;
use ratiomaster_core::torrent::TorrentMetadata;
use serde::{Deserialize, Serialize};

use crate::files;
use crate::log::LogStore;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct TorrentEntry {
    pub info_hash: String,
    pub client_name: String,
    pub upload_rate_ki_b: i32,
    pub download_rate_ki_b: i32,
    pub initial_percent: f64,
    pub stop_kind_index: i64,
    pub stop_value: f64,
    pub custom_peer_id: String,
    pub custom_key: String,
    pub custom_port: i32,
    pub custom_num_want: i32,
    /// What all the runs of this torrent sent, in bytes.
    pub total_uploaded: i64,
    /// What all the runs of this torrent received, in bytes.
    pub total_downloaded: i64,
    /// The torrent was running when RatioMaster closed (or the session of the user ended).
    pub was_running: bool,
}

impl Default for TorrentEntry {
    fn default() -> Self {
        Self {
            info_hash: String::new(),
            client_name: String::new(),
            upload_rate_ki_b: 0,
            download_rate_ki_b: 0,
            initial_percent: 100.0,
            stop_kind_index: 0,
            stop_value: 0.0,
            custom_peer_id: String::new(),
            custom_key: String::new(),
            custom_port: 0,
            custom_num_want: 0,
            total_uploaded: 0,
            total_downloaded: 0,
            was_running: false,
        }
    }
}

/// Converts a typed number (NaN when the field is empty) to a bounded integer, rounding half to even.
#[must_use]
pub fn to_int(value: f64, max: i32) -> i32 {
    if !value.is_finite() {
        return 0;
    }
    #[allow(clippy::cast_possible_truncation)]
    let rounded = value.round_ties_even().clamp(0.0, f64::from(max)) as i32;
    rounded
}

fn clean(value: f64, max: f64) -> f64 {
    if value.is_finite() { value.clamp(0.0, max) } else { 0.0 }
}

impl TorrentEntry {
    /// A copy that is always safe to save and to feed to a session.
    #[must_use]
    pub fn normalized(&self) -> Self {
        Self {
            info_hash: self.info_hash.clone(),
            client_name: self.client_name.clone(),
            upload_rate_ki_b: self.upload_rate_ki_b.max(0),
            download_rate_ki_b: self.download_rate_ki_b.max(0),
            initial_percent: clean(self.initial_percent, 100.0),
            stop_kind_index: self.stop_kind_index.clamp(0, StopKind::RatioAbove.index()),
            stop_value: clean(self.stop_value, 1_000_000_000.0),
            custom_peer_id: self.custom_peer_id.trim().to_owned(),
            custom_key: self.custom_key.trim().to_owned(),
            custom_port: self.custom_port.clamp(0, 65535),
            custom_num_want: self.custom_num_want.clamp(0, 1000),
            total_uploaded: self.total_uploaded.max(0),
            total_downloaded: self.total_downloaded.max(0),
            was_running: self.was_running,
        }
    }
}

/// Why a typed peer id cannot be sent, or `None` when it can (an empty one is generated).
#[must_use]
pub fn check_peer_id(peer_id: &str) -> Option<String> {
    let peer_id = peer_id.trim();
    if peer_id.is_empty() {
        return None;
    }
    let length = percent::decode(peer_id).len();
    (length != 20).then(|| format!("The peer ID must be 20 bytes; this one is {length}. Escape bytes as %xx."))
}

pub struct LoadedTorrent {
    pub torrent: Arc<TorrentMetadata>,
    pub entry: TorrentEntry,
}

pub struct TorrentLibrary {
    root: PathBuf,
    log: LogStore,
}

impl TorrentLibrary {
    #[must_use]
    pub fn new(root: PathBuf, log: LogStore) -> Self {
        Self { root, log }
    }

    #[must_use]
    pub fn index_path(&self) -> PathBuf {
        self.root.join("torrents.json")
    }

    #[must_use]
    pub fn files_directory(&self) -> PathBuf {
        self.root.join("torrents")
    }

    #[must_use]
    pub fn stored_path(&self, info_hash: &str) -> PathBuf {
        self.files_directory().join(format!("{info_hash}.torrent"))
    }

    #[must_use]
    pub fn load_all(&self) -> Vec<LoadedTorrent> {
        let index = self.index_path();
        let entries: Vec<TorrentEntry> = match std::fs::read_to_string(&index) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Vec::new(),
            Err(error) => {
                self.log.warn(format!(
                    "Could not read the torrent list: {}",
                    files::io_message(&error)
                ));
                return Vec::new();
            }
            Ok(text) => match serde_json::from_str(&text) {
                Ok(entries) => entries,
                Err(error) => {
                    let kept = files::move_aside(&index)
                        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
                        .map(|name| format!(" The unreadable file was kept as {name}."))
                        .unwrap_or_default();
                    self.log.warn(format!("Could not read the torrent list: {error}{kept}"));
                    return Vec::new();
                }
            },
        };
        entries
            .into_iter()
            .filter_map(
                |entry| match TorrentMetadata::load(&self.stored_path(&entry.info_hash)) {
                    Ok(torrent) => Some(LoadedTorrent {
                        torrent: Arc::new(torrent),
                        entry,
                    }),
                    Err(error) => {
                        self.log
                            .warn(format!("Skipped torrent {}: {}", entry.info_hash, error.0));
                        None
                    }
                },
            )
            .collect()
    }

    /// Parses a .torrent file and stores a private copy of it.
    pub fn import(&self, path: &Path) -> Result<TorrentMetadata, String> {
        if path.as_os_str().is_empty() {
            return Err("The file path is empty.".into());
        }
        let bytes = std::fs::read(path).map_err(|e| files::io_message(&e))?;
        let torrent = TorrentMetadata::parse(&bytes).map_err(|e| e.0)?;
        std::fs::create_dir_all(self.files_directory()).map_err(|e| files::io_message(&e))?;
        std::fs::write(self.stored_path(&torrent.info_hash_hex()), &bytes).map_err(|e| files::io_message(&e))?;
        Ok(torrent)
    }

    pub fn delete(&self, info_hash: &str) {
        if let Err(error) = std::fs::remove_file(self.stored_path(info_hash))
            && error.kind() != std::io::ErrorKind::NotFound
        {
            self.log.warn(format!(
                "Could not delete the stored copy of {info_hash}: {}",
                files::io_message(&error)
            ));
        }
    }

    pub fn save(&self, entries: &[TorrentEntry]) {
        let normalized: Vec<TorrentEntry> = entries.iter().map(TorrentEntry::normalized).collect();
        let json = serde_json::to_string_pretty(&normalized).unwrap_or_else(|_| "[]".into());
        if let Err(error) = files::write_atomic(&self.index_path(), json.as_bytes()) {
            self.log.warn(format!(
                "Could not save the torrent list: {}",
                files::io_message(&error)
            ));
        }
    }
}
