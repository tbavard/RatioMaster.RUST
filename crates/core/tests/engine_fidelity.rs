#[path = "support/session_kit.rs"]
mod kit;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use kit::{
    FakeTracker, SessionBuilder, advance, create_torrent, event_of, int, reply, start_and_wait_running, text,
    wait_until,
};
use ratiomaster_core::bencode::BDict;
use ratiomaster_core::clients::ClientProfile;
use ratiomaster_core::engine::{ManualClock, RatioSession, SessionSettings, SessionSnapshot, SessionState};
use ratiomaster_core::tracker::TrackerError;
use regex::Regex;
use rstest::rstest;

fn settings() -> SessionSettings {
    SessionSettings {
        port: 51413,
        upload_rate: 16384,
        download_rate: 0,
        initial_percent_complete: 100.0,
        interval: 120,
        request_scrape: false,
        ..SessionSettings::default()
    }
}

fn create(
    tracker: &Arc<FakeTracker>,
    clock: &ManualClock,
    settings: SessionSettings,
    profile: Option<ClientProfile>,
    extra_trackers: &[&str],
) -> Arc<RatioSession> {
    let mut builder = SessionBuilder::new(1_000_000);
    builder.torrent = create_torrent(1_000_000, extra_trackers);
    if let Some(profile) = profile {
        builder.profile = profile;
    }
    builder.build(tracker, clock, settings)
}

fn key_of(url: &str) -> String {
    Regex::new("[?&]key=([^&]*)").unwrap().captures(url).unwrap()[1].to_owned()
}

fn host_of(url: &str) -> String {
    ratiomaster_core::tracker_url::TrackerUrl::parse(url).unwrap().host()
}

#[tokio::test]
async fn a_completed_event_the_tracker_did_not_get_is_sent_again() {
    let (tracker, clock) = (FakeTracker::new(), ManualClock::new());
    let fail = Arc::new(AtomicBool::new(true));
    let failing = fail.clone();
    tracker.set_handler(move |url| {
        if failing.load(Ordering::SeqCst) && event_of(url.as_str()) == "completed" {
            Err(TrackerError::new("lost"))
        } else {
            Ok(BDict::new())
        }
    });
    let session = create(
        &tracker,
        &clock,
        SessionSettings {
            initial_percent_complete: 0.0,
            download_rate: 600_000,
            ..settings()
        },
        None,
        &[],
    );
    start_and_wait_running(&session).await;
    advance(&session, &clock, 2).await;
    wait_until(|| tracker.announces().len() == 2).await;
    fail.store(false, Ordering::SeqCst);
    advance(&session, &clock, 60).await;
    wait_until(|| tracker.announces().len() == 3).await;
    advance(&session, &clock, 120).await;
    wait_until(|| tracker.announces().len() == 4).await;
    assert_eq!(tracker.events(), ["started", "completed", "completed", "none"]);
}

#[tokio::test]
async fn a_torrent_complete_from_the_start_never_announces_completed() {
    let (tracker, clock) = (FakeTracker::new(), ManualClock::new());
    let session = create(&tracker, &clock, settings(), None, &[]);
    start_and_wait_running(&session).await;
    advance(&session, &clock, 120).await;
    wait_until(|| tracker.announces().len() == 2).await;
    assert_eq!(tracker.events(), ["started", "none"]);
}

fn t_example_down(tracker: &Arc<FakeTracker>) -> Arc<AtomicBool> {
    let down = Arc::new(AtomicBool::new(false));
    let flag = down.clone();
    tracker.set_handler(move |url| {
        if flag.load(Ordering::SeqCst) && url.host() == "t.example" {
            Err(TrackerError::new("down"))
        } else {
            Ok(BDict::new())
        }
    });
    down
}

#[tokio::test]
async fn after_a_failover_the_next_tracker_gets_its_own_started() {
    let (tracker, clock) = (FakeTracker::new(), ManualClock::new());
    let down = t_example_down(&tracker);
    let session = create(&tracker, &clock, settings(), None, &["http://u.example/announce"]);
    start_and_wait_running(&session).await;
    down.store(true, Ordering::SeqCst);
    advance(&session, &clock, 120).await;
    wait_until(|| tracker.announces().len() == 2).await;
    advance(&session, &clock, 60).await;
    wait_until(|| tracker.announces().len() == 3).await;
    assert_eq!(tracker.hosts(), ["t.example", "t.example", "u.example"]);
    assert_eq!(tracker.events(), ["started", "none", "started"]);
}

#[tokio::test]
async fn every_tracker_that_accepted_the_started_gets_the_stopped() {
    let (tracker, clock) = (FakeTracker::new(), ManualClock::new());
    let down = t_example_down(&tracker);
    let session = create(&tracker, &clock, settings(), None, &["http://u.example/announce"]);
    start_and_wait_running(&session).await;
    down.store(true, Ordering::SeqCst);
    advance(&session, &clock, 120).await;
    wait_until(|| tracker.announces().len() == 2).await;
    advance(&session, &clock, 60).await;
    wait_until(|| tracker.announces().len() == 3).await;
    down.store(false, Ordering::SeqCst);
    session.stop().await;
    let stopped: Vec<_> = tracker
        .announces()
        .into_iter()
        .filter(|u| event_of(u) == "stopped")
        .map(|u| host_of(&u))
        .collect();
    assert_eq!(stopped, ["t.example", "u.example"]);
    assert_eq!(session.snapshot().state, SessionState::Stopped);
}

#[tokio::test]
async fn no_stopped_goes_to_a_tracker_that_never_accepted_the_started() {
    let (tracker, clock) = (FakeTracker::new(), ManualClock::new());
    tracker.set_handler(|_| Err(TrackerError::new("down")));
    let session = create(&tracker, &clock, settings(), None, &[]);
    start_and_wait_running(&session).await;
    wait_until(|| tracker.announces().len() == 1).await;
    session.stop().await;
    assert_eq!(tracker.events(), ["started"]);
    assert_eq!(session.snapshot().state, SessionState::Stopped);
}

#[tokio::test]
async fn a_stopped_announce_that_panics_does_not_break_the_stop() {
    let (tracker, clock) = (FakeTracker::new(), ManualClock::new());
    tracker.set_handler(|url| {
        if event_of(url.as_str()) == "stopped" {
            panic!("boom")
        } else {
            Ok(BDict::new())
        }
    });
    let session = create(&tracker, &clock, settings(), None, &[]);
    start_and_wait_running(&session).await;
    session.stop().await;
    assert_eq!(session.snapshot().state, SessionState::Stopped);
}

#[tokio::test]
async fn the_tracker_id_is_sent_back_with_the_next_announces() {
    let (tracker, clock) = (FakeTracker::new(), ManualClock::new());
    tracker.set_handler(|_| Ok(reply(&[("tracker id", text("abc 1"))])));
    let session = create(&tracker, &clock, settings(), None, &[]);
    start_and_wait_running(&session).await;
    advance(&session, &clock, 120).await;
    wait_until(|| tracker.announces().len() == 2).await;
    let announces = tracker.announces();
    assert!(!announces[0].contains("trackerid"));
    assert!(announces[1].ends_with("&trackerid=abc%201"), "{}", announces[1]);
}

#[tokio::test]
async fn each_failure_in_a_row_doubles_the_wait_before_the_next_attempt() {
    let (tracker, clock) = (FakeTracker::new(), ManualClock::new());
    tracker.set_handler(|_| Err(TrackerError::new("down")));
    let session = create(&tracker, &clock, settings(), None, &[]);
    start_and_wait_running(&session).await;
    advance(&session, &clock, 60).await;
    wait_until(|| tracker.announces().len() == 2).await;
    advance(&session, &clock, 119).await;
    assert_eq!(tracker.announces().len(), 2);
    advance(&session, &clock, 1).await;
    wait_until(|| tracker.announces().len() == 3).await;
}

#[tokio::test]
async fn a_refusal_waits_as_long_as_the_tracker_asks() {
    let (tracker, clock) = (FakeTracker::new(), ManualClock::new());
    let calls = Arc::new(AtomicUsize::new(0));
    let counter = calls.clone();
    tracker.set_handler(move |_| {
        if counter.fetch_add(1, Ordering::SeqCst) == 1 {
            Ok(reply(&[("failure reason", text("busy")), ("retry in", int(3))]))
        } else {
            Ok(BDict::new())
        }
    });
    let session = create(
        &tracker,
        &clock,
        SessionSettings {
            ignore_tracker_failure: true,
            ..settings()
        },
        None,
        &[],
    );
    start_and_wait_running(&session).await;
    advance(&session, &clock, 120).await;
    wait_until(|| tracker.announces().len() == 2).await;
    advance(&session, &clock, 179).await;
    assert_eq!(tracker.announces().len(), 2);
    advance(&session, &clock, 1).await;
    wait_until(|| tracker.announces().len() == 3).await;
}

#[tokio::test]
async fn a_tracker_that_says_never_ends_the_session() {
    let (tracker, clock) = (FakeTracker::new(), ManualClock::new());
    let calls = Arc::new(AtomicUsize::new(0));
    let counter = calls.clone();
    tracker.set_handler(move |_| {
        if counter.fetch_add(1, Ordering::SeqCst) == 0 {
            Ok(BDict::new())
        } else {
            Ok(reply(&[
                ("failure reason", text("banned")),
                ("retry in", text("never")),
            ]))
        }
    });
    let session = create(&tracker, &clock, settings(), None, &[]);
    start_and_wait_running(&session).await;
    advance(&session, &clock, 120).await;
    wait_until(|| session.snapshot().state == SessionState::Faulted).await;
    assert_eq!(session.snapshot().last_error.as_deref(), Some("banned"));
}

#[tokio::test]
async fn counters_start_with_the_first_tracker_answer() {
    let (tracker, clock) = (FakeTracker::new(), ManualClock::new());
    let down = Arc::new(AtomicBool::new(true));
    let flag = down.clone();
    tracker.set_handler(move |_| {
        if flag.load(Ordering::SeqCst) {
            Err(TrackerError::new("down"))
        } else {
            Ok(BDict::new())
        }
    });
    let session = create(&tracker, &clock, settings(), None, &[]);
    start_and_wait_running(&session).await;
    advance(&session, &clock, 10).await;
    assert_eq!(session.snapshot().uploaded, 0);
    down.store(false, Ordering::SeqCst);
    advance(&session, &clock, 50).await;
    wait_until(|| tracker.announces().len() == 2).await;
    advance(&session, &clock, 3).await;
    assert_eq!(session.snapshot().uploaded, 16384 * 3);
}

#[tokio::test]
async fn a_refusal_ignored_on_purpose_still_lets_the_counters_run() {
    let (tracker, clock) = (FakeTracker::new(), ManualClock::new());
    tracker.set_handler(|_| Ok(reply(&[("failure reason", text("no"))])));
    let session = create(
        &tracker,
        &clock,
        SessionSettings {
            ignore_tracker_failure: true,
            ..settings()
        },
        None,
        &[],
    );
    start_and_wait_running(&session).await;
    advance(&session, &clock, 3).await;
    assert_eq!(session.snapshot().uploaded, 16384 * 3);
}

#[tokio::test]
async fn a_client_that_rotates_its_key_sends_a_new_one_when_it_is_due() {
    let (tracker, clock) = (FakeTracker::new(), ManualClock::new());
    let profile = ClientProfile {
        name: "Rotating".into(),
        key_template: "$hex:8:false:true".into(),
        ..kit::profile()
    };
    let session = create(
        &tracker,
        &clock,
        SessionSettings {
            interval: 300,
            key_refresh: Some(Duration::from_secs(600)),
            ..settings()
        },
        Some(profile),
        &[],
    );
    start_and_wait_running(&session).await;
    for count in 2..=4 {
        advance(&session, &clock, 300).await;
        wait_until(|| tracker.announces().len() == count).await;
    }
    let keys: Vec<_> = tracker.announces().iter().map(|u| key_of(u)).collect();
    assert_eq!(keys[0], keys[1]);
    assert_ne!(keys[1], keys[2]);
    assert!(Regex::new("^[0-9A-F]{8}$").unwrap().is_match(&keys[2]));
    assert_eq!(keys[2], keys[3]);
}

#[tokio::test]
async fn without_rotation_the_key_stays_the_same() {
    let (tracker, clock) = (FakeTracker::new(), ManualClock::new());
    let session = create(
        &tracker,
        &clock,
        SessionSettings {
            interval: 600,
            ..settings()
        },
        None,
        &[],
    );
    start_and_wait_running(&session).await;
    advance(&session, &clock, 600).await;
    wait_until(|| tracker.announces().len() == 2).await;
    assert!(tracker.announces().iter().all(|u| key_of(u) == "KEY1"));
}

#[tokio::test]
async fn without_a_port_the_client_port_range_is_used() {
    let (tracker, clock) = (FakeTracker::new(), ManualClock::new());
    let profile = ClientProfile {
        name: "Ranged".into(),
        port_ranges: "20000-20010".into(),
        ..kit::profile()
    };
    let session = create(
        &tracker,
        &clock,
        SessionSettings { port: 0, ..settings() },
        Some(profile),
        &[],
    );
    assert!((20000..=20010).contains(&session.snapshot().port));
}

#[rstest]
#[case(0, 0, 1000, None)]
#[case(500, 500, 1000, Some(50.0))]
#[case(1, 999_999, 1_000_000, Some(0.0))]
#[case(999_999, 1, 1_000_000, Some(99.99))]
#[case(1000, 0, 1000, Some(100.0))]
fn the_progress_to_resume_from_is_rounded_down(
    #[case] downloaded: i64,
    #[case] left: i64,
    #[case] total: i64,
    #[case] expected: Option<f64>,
) {
    let snapshot = SessionSnapshot {
        downloaded,
        left,
        total_size: total,
        ..create_snapshot()
    };
    assert_eq!(snapshot.resume_percent(), expected);
}

fn create_snapshot() -> SessionSnapshot {
    let tracker = FakeTracker::new();
    let clock = ManualClock::new();
    create(&tracker, &clock, settings(), None, &[]).snapshot()
}
