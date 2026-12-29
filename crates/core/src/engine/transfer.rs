//! Counts what a client sends and receives. Like a real client, it only reports whole verified pieces as done:
//! "left" is the size minus those pieces, and nothing can be uploaded before the first piece is complete.

use std::time::Duration;

use rand::Rng;

use super::model::RateJitter;

#[derive(Debug, Clone)]
pub struct TransferState {
    piece_length: i64,
    /// Bytes on disk, the piece being downloaded included.
    received: i64,
    pub total_size: i64,
    pub uploaded: i64,
    /// What was downloaded since the session started; the part already on disk is not counted.
    pub downloaded: i64,
    /// Bytes per second.
    pub upload_rate: i64,
    /// Bytes per second.
    pub download_rate: i64,
    /// Bytes per second actually added during the last tick, random variation included.
    pub current_upload_rate: i64,
    pub current_download_rate: i64,
    pub upload_jitter: Option<RateJitter>,
    pub download_jitter: Option<RateJitter>,
    pub upload_suspended: bool,
}

impl TransferState {
    #[must_use]
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
    pub fn new(
        total_size: i64,
        initial_percent_complete: f64,
        upload_rate: i64,
        download_rate: i64,
        piece_length: i64,
    ) -> Self {
        let total_size = total_size.max(0);
        let percent = if initial_percent_complete.is_nan() {
            0.0
        } else {
            initial_percent_complete.clamp(0.0, 100.0)
        };
        let mut state = Self {
            piece_length: piece_length.max(0),
            received: 0,
            total_size,
            uploaded: 0,
            downloaded: 0,
            upload_rate: upload_rate.max(0),
            download_rate: download_rate.max(0),
            current_upload_rate: 0,
            current_download_rate: 0,
            upload_jitter: None,
            download_jitter: None,
            upload_suspended: false,
        };
        state.received = if percent >= 100.0 {
            total_size
        } else {
            state.verified((total_size as f64 * percent / 100.0) as i64)
        };
        state
    }

    /// The size minus the verified pieces, as a real client reports it to the tracker.
    #[must_use]
    pub fn left(&self) -> i64 {
        self.total_size - self.verified(self.received)
    }

    #[must_use]
    pub fn is_seeding(&self) -> bool {
        self.received >= self.total_size
    }

    /// A client shares only the pieces it has.
    #[must_use]
    pub fn has_pieces(&self) -> bool {
        self.verified(self.received) > 0
    }

    /// Credits the elapsed time; returns true once, when the download completes.
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
    pub fn advance<R: Rng + ?Sized>(&mut self, elapsed: Duration, random: &mut R) -> bool {
        let seconds = elapsed.as_secs_f64();
        if seconds <= 0.0 {
            return false;
        }
        let uploaded_now = if self.upload_suspended || !self.has_pieces() {
            0
        } else {
            let jitter = self.upload_jitter.map_or(0, |j| j.next_bytes(random));
            scale(self.upload_rate + jitter, seconds)
        };
        self.uploaded += uploaded_now;
        self.current_upload_rate = (uploaded_now as f64 / seconds) as i64;
        if self.is_seeding() {
            self.current_download_rate = 0;
            return false;
        }
        let downloaded_now = if self.download_rate > 0 {
            let jitter = self.download_jitter.map_or(0, |j| j.next_bytes(random));
            (self.total_size - self.received).min(scale(self.download_rate + jitter, seconds))
        } else {
            0
        };
        self.downloaded += downloaded_now;
        self.received += downloaded_now;
        self.current_download_rate = (downloaded_now as f64 / seconds) as i64;
        if !self.is_seeding() {
            return false;
        }
        self.download_rate = 0;
        true
    }

    /// The whole pieces within `bytes`; the last, shorter piece counts once all of it is there.
    fn verified(&self, bytes: i64) -> i64 {
        if bytes >= self.total_size {
            return self.total_size;
        }
        if self.piece_length > 0 {
            bytes / self.piece_length * self.piece_length
        } else {
            bytes
        }
    }
}

#[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
fn scale(bytes_per_second: i64, seconds: f64) -> i64 {
    if bytes_per_second <= 0 {
        0
    } else {
        (bytes_per_second as f64 * seconds) as i64
    }
}
