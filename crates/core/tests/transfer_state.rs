use std::time::Duration;

use rand::SeedableRng;
use rand::rngs::StdRng;
use ratiomaster_core::engine::{RateJitter, TransferState};

const SECOND: Duration = Duration::from_secs(1);

struct Fixture {
    state: TransferState,
    random: StdRng,
}

impl Fixture {
    fn new(total: i64, percent: f64, up: i64, down: i64, piece_length: i64) -> Self {
        Self {
            state: TransferState::new(total, percent, up, down, piece_length),
            random: StdRng::seed_from_u64(1),
        }
    }

    fn default() -> Self {
        Self::new(1_000_000, 50.0, 1000, 500, 0)
    }

    fn advance(&mut self, elapsed: Duration) -> bool {
        self.state.advance(elapsed, &mut self.random)
    }
}

#[test]
fn left_counts_only_whole_pieces() {
    let mut f = Fixture::new(100_000, 25.0, 1000, 10_000, 16384);
    assert_eq!(f.state.left(), 100_000 - 16384);
    f.advance(SECOND);
    assert_eq!(f.state.left(), 100_000 - 16384);
    f.advance(SECOND);
    assert_eq!(f.state.left(), 100_000 - 2 * 16384);
    assert_eq!(f.state.downloaded, 20_000);
}

#[test]
fn the_last_shorter_piece_counts_once_it_is_all_there() {
    let mut f = Fixture::new(40_000, 50.0, 1000, 100_000, 16384);
    assert!(f.advance(SECOND));
    assert_eq!(f.state.left(), 0);
    assert!(f.state.is_seeding());
}

#[test]
fn nothing_is_uploaded_before_the_first_piece_is_complete() {
    let mut f = Fixture::new(100_000, 0.0, 5000, 20_000, 16384);
    f.advance(SECOND);
    assert_eq!(f.state.uploaded, 0);
    f.advance(SECOND);
    assert_eq!(f.state.uploaded, 5000);
}

#[test]
fn starts_from_the_initial_percentage() {
    let f = Fixture::new(1_000_000, 25.0, 1000, 500, 0);
    assert_eq!(f.state.downloaded, 0);
    assert_eq!(f.state.left(), 750_000);
    assert!(!f.state.is_seeding());
}

#[test]
fn a_complete_torrent_starts_with_nothing_downloaded_and_nothing_left() {
    let f = Fixture::new(1_000_000, 100.0, 1000, 500, 0);
    assert_eq!(f.state.downloaded, 0);
    assert_eq!(f.state.left(), 0);
    assert!(f.state.is_seeding());
}

#[test]
fn only_the_missing_part_is_downloaded_before_the_torrent_completes() {
    let mut f = Fixture::new(1_000_000, 99.9, 1000, 5000, 0);
    assert!(f.advance(SECOND));
    assert_eq!(f.state.downloaded, 1000);
    assert_eq!(f.state.left(), 0);
    assert_eq!(f.state.download_rate, 0);
}

#[test]
fn advances_proportionally_to_elapsed_time() {
    let mut f = Fixture::default();
    f.advance(Duration::from_secs(10));
    assert_eq!(f.state.uploaded, 10_000);
    assert_eq!(f.state.downloaded, 5_000);
    assert_eq!(f.state.left(), 495_000);
}

#[test]
fn completing_the_download_is_reported_once_and_clamps_counters() {
    let mut f = Fixture::new(1000, 0.0, 1000, 600, 0);
    assert!(!f.advance(SECOND));
    assert!(f.advance(SECOND));
    assert!(!f.advance(SECOND));
    assert_eq!(f.state.downloaded, 1000);
    assert_eq!(f.state.left(), 0);
    assert_eq!(f.state.download_rate, 0);
    assert!(f.state.is_seeding());
}

#[test]
fn a_seeder_keeps_uploading_without_downloading() {
    let mut f = Fixture::new(1_000_000, 100.0, 1000, 500, 0);
    assert!(!f.advance(SECOND));
    assert_eq!(f.state.uploaded, 1000);
    assert_eq!(f.state.downloaded, 0);
}

#[test]
fn suspended_upload_adds_nothing() {
    let mut f = Fixture::default();
    f.state.upload_suspended = true;
    f.advance(Duration::from_secs(5));
    assert_eq!(f.state.uploaded, 0);
    assert_eq!(f.state.downloaded, 2_500);
}

#[test]
fn jitter_adds_kibibytes_within_range() {
    let mut f = Fixture::new(1_000_000, 50.0, 0, 500, 0);
    f.state.upload_jitter = Some(RateJitter::new(5, 10));
    for _ in 0..50 {
        let before = f.state.uploaded;
        f.advance(SECOND);
        assert!((5 * 1024..=10 * 1024).contains(&(f.state.uploaded - before)));
    }
}

#[test]
fn current_rates_report_what_was_really_added_including_the_variation() {
    let mut f = Fixture::default();
    f.state.upload_jitter = Some(RateJitter::new(5, 10));
    f.advance(SECOND);
    assert!((1000 + 5 * 1024..=1000 + 10 * 1024).contains(&f.state.current_upload_rate));
    assert_eq!(f.state.uploaded, f.state.current_upload_rate);
    assert_eq!(f.state.current_download_rate, 500);
}

#[test]
fn current_rates_are_zero_when_upload_is_paused_and_when_seeding() {
    let mut f = Fixture::new(1_000_000, 100.0, 1000, 500, 0);
    f.state.upload_suspended = true;
    f.advance(SECOND);
    assert_eq!(f.state.current_upload_rate, 0);
    assert_eq!(f.state.current_download_rate, 0);
}

#[test]
fn jitter_bounds_can_be_given_in_any_order() {
    let mut f = Fixture::new(1_000_000, 50.0, 0, 500, 0);
    f.state.upload_jitter = Some(RateJitter::new(10, 5));
    f.advance(SECOND);
    assert!((5 * 1024..=10 * 1024).contains(&f.state.uploaded));
}

#[test]
fn zero_elapsed_time_changes_nothing() {
    let mut f = Fixture::default();
    f.advance(Duration::ZERO);
    assert_eq!(f.state.uploaded, 0);
}

#[test]
fn empty_torrent_is_a_seeder() {
    assert!(Fixture::new(0, 50.0, 1000, 500, 0).state.is_seeding());
}
