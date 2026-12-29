//! The settings and the observable state of a session.

use std::fmt;
use std::time::Duration;

use rand::{Rng, RngExt};

use crate::format::round2_even;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum SessionState {
    Idle,
    Starting,
    Running,
    Stopping,
    Stopped,
    Faulted,
}

/// The order is stored in torrents.json as an index and must not change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StopKind {
    #[default]
    Never,
    AfterSeconds,
    SeedersBelow,
    LeechersBelow,
    UploadedAboveMiB,
    DownloadedAboveMiB,
    LeechersPerSeederBelow,
    /// The ratio of the torrent over all its runs reached the value.
    RatioAbove,
}

impl StopKind {
    pub const ALL: [StopKind; 8] = [
        StopKind::Never,
        StopKind::AfterSeconds,
        StopKind::SeedersBelow,
        StopKind::LeechersBelow,
        StopKind::UploadedAboveMiB,
        StopKind::DownloadedAboveMiB,
        StopKind::LeechersPerSeederBelow,
        StopKind::RatioAbove,
    ];

    #[must_use]
    pub fn from_index(index: i64) -> Self {
        Self::ALL[usize::try_from(index.clamp(0, 7)).unwrap_or(0)]
    }

    #[must_use]
    pub fn index(self) -> i64 {
        Self::ALL
            .iter()
            .position(|k| *k == self)
            .map_or(0, |i| i64::try_from(i).unwrap_or(0))
    }
}

impl fmt::Display for StopKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self, f)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct StopCondition {
    pub kind: StopKind,
    pub value: f64,
}

impl StopCondition {
    pub const NEVER: StopCondition = StopCondition {
        kind: StopKind::Never,
        value: 0.0,
    };

    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn is_met(&self, s: &SessionSnapshot) -> bool {
        let v = self.value;
        match self.kind {
            StopKind::Never => false,
            StopKind::AfterSeconds => v > 0.0 && s.elapsed.as_secs_f64() >= v,
            StopKind::SeedersBelow => s.seeders.is_some_and(|seeders| f64::from(seeders) < v),
            StopKind::LeechersBelow => s.leechers.is_some_and(|leechers| f64::from(leechers) < v),
            StopKind::UploadedAboveMiB => s.uploaded as f64 > v * 1024.0 * 1024.0,
            StopKind::DownloadedAboveMiB => s.downloaded as f64 > v * 1024.0 * 1024.0,
            StopKind::LeechersPerSeederBelow => match (s.seeders, s.leechers) {
                (Some(seeders), Some(leechers)) if seeders > 0 => f64::from(leechers) / f64::from(seeders) < v,
                _ => false,
            },
            StopKind::RatioAbove => v > 0.0 && s.all_time_ratio().is_some_and(|ratio| ratio >= v),
        }
    }
}

/// A random amount, in KiB/s, drawn between two bounds given in any order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RateJitter {
    pub min_kib_per_second: i32,
    pub max_kib_per_second: i32,
}

impl RateJitter {
    #[must_use]
    pub fn new(min: i32, max: i32) -> Self {
        Self {
            min_kib_per_second: min,
            max_kib_per_second: max,
        }
    }

    pub fn next_bytes<R: Rng + ?Sized>(&self, random: &mut R) -> i64 {
        let low = self.min_kib_per_second.min(self.max_kib_per_second);
        let high = self.min_kib_per_second.max(self.max_kib_per_second);
        i64::from(random.random_range(low..=high)) * 1024
    }
}

#[derive(Debug, Clone)]
pub struct SessionSettings {
    /// Reported listening port; 0 picks one from the client's ranges.
    pub port: i32,
    /// Peers requested from the tracker; 0 uses the client's default.
    pub num_want: i32,
    /// How often a new key is drawn, for clients that do it (uTorrent); `None` keeps the same key.
    pub key_refresh: Option<Duration>,
    /// Bytes per second.
    pub upload_rate: i64,
    /// Bytes per second.
    pub download_rate: i64,
    pub initial_percent_complete: f64,
    /// Seconds.
    pub interval: i32,
    /// Per-second amount added to the upload rate.
    pub upload_jitter: Option<RateJitter>,
    pub download_jitter: Option<RateJitter>,
    /// When set, the upload rate is redrawn in this range at every announce.
    pub randomize_upload_on_announce: Option<RateJitter>,
    pub randomize_download_on_announce: Option<RateJitter>,
    pub request_scrape: bool,
    pub pause_upload_without_leechers: bool,
    pub ignore_tracker_failure: bool,
    /// Answer BitTorrent handshakes on the announced port while the session runs.
    pub listen_for_peers: bool,
    pub stop_condition: StopCondition,
    /// What earlier runs of this torrent sent, for the totals and the ratio over all runs.
    pub prior_uploaded: i64,
    pub prior_downloaded: i64,
    /// Value of the {localip} placeholder.
    pub local_ip: String,
}

impl Default for SessionSettings {
    fn default() -> Self {
        Self {
            port: 0,
            num_want: 0,
            key_refresh: None,
            upload_rate: 60 * 1024,
            download_rate: 25 * 1024,
            initial_percent_complete: 0.0,
            interval: 1800,
            upload_jitter: None,
            download_jitter: None,
            randomize_upload_on_announce: None,
            randomize_download_on_announce: None,
            request_scrape: true,
            pause_upload_without_leechers: true,
            ignore_tracker_failure: false,
            listen_for_peers: false,
            stop_condition: StopCondition::NEVER,
            prior_uploaded: 0,
            prior_downloaded: 0,
            local_ip: "127.0.0.1".into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SessionSnapshot {
    pub state: SessionState,
    pub uploaded: i64,
    pub downloaded: i64,
    pub left: i64,
    pub total_size: i64,
    pub upload_rate: i64,
    pub download_rate: i64,
    /// Upload speed of the last second, random variation included (bytes per second).
    pub actual_upload_rate: i64,
    pub actual_download_rate: i64,
    pub seeders: Option<i32>,
    pub leechers: Option<i32>,
    pub interval: i32,
    pub elapsed: Duration,
    pub until_next_announce: Duration,
    /// Zero when "Announce now" is allowed, otherwise the time left before it is.
    pub until_manual_announce: Duration,
    pub port: u16,
    pub last_error: Option<String>,
    /// True when the session ended because its stop condition was met.
    pub stop_condition_met: bool,
    pub prior_uploaded: i64,
    pub prior_downloaded: i64,
}

impl SessionSnapshot {
    #[must_use]
    pub fn all_time_uploaded(&self) -> i64 {
        self.prior_uploaded + self.uploaded
    }

    #[must_use]
    pub fn all_time_downloaded(&self) -> i64 {
        self.prior_downloaded + self.downloaded
    }

    /// The ratio over all runs: uploaded divided by what was downloaded, or by the size when it was already complete.
    #[must_use]
    pub fn all_time_ratio(&self) -> Option<f64> {
        ratio_of(self.all_time_uploaded(), self.all_time_downloaded(), self.total_size)
    }

    #[must_use]
    pub fn ratio(&self) -> Option<f64> {
        ratio_of(self.uploaded, self.downloaded, self.total_size)
    }

    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn percent_complete(&self) -> f64 {
        if self.total_size == 0 {
            return 100.0;
        }
        round2_even((self.total_size - self.left) as f64 * 100.0 / self.total_size as f64)
    }

    /// The progress to start the next run from, rounded down to 0.01 % so a torrent never resumes as complete
    /// before it is; `None` when this run downloaded nothing.
    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn resume_percent(&self) -> Option<f64> {
        if self.downloaded > 0 && self.total_size > 0 {
            Some(((self.total_size - self.left) as f64 * 10000.0 / self.total_size as f64).floor() / 100.0)
        } else {
            None
        }
    }
}

/// The ratio is hidden until 100 KiB have been downloaded, or the torrent is at least that large.
#[must_use]
#[allow(clippy::cast_precision_loss)]
pub fn ratio_of(uploaded: i64, downloaded: i64, size: i64) -> Option<f64> {
    let basis = if downloaded / 1024 >= 100 { downloaded } else { size };
    if basis / 1024 < 100 {
        None
    } else {
        Some(round2_even(uploaded as f64 / basis as f64))
    }
}
