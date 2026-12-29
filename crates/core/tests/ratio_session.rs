#[path = "support/session_kit.rs"]
mod kit;

use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kit::{
    FakeTracker, SessionBuilder, advance, create_session, create_torrent, int, is_scrape, param, reply,
    start_and_wait_running, text, wait_until,
};
use ratiomaster_core::bencode::{BDict, BValue};
use ratiomaster_core::engine::{
    ManualClock, RateJitter, SessionSettings, SessionSnapshot, SessionState, StopCondition, StopKind,
};
use ratiomaster_core::tracker::TrackerError;

fn settings() -> SessionSettings {
    SessionSettings {
        port: 51413,
        upload_rate: 16384,
        download_rate: 0,
        initial_percent_complete: 100.0,
        interval: 60,
        request_scrape: false,
        ..SessionSettings::default()
    }
}

fn swarm(seeders: i64, leechers: i64, interval: Option<i64>) -> BDict {
    let mut dict = reply(&[("complete", int(seeders)), ("incomplete", int(leechers))]);
    if let Some(value) = interval {
        dict.insert("interval", int(value));
    }
    dict
}

fn setup() -> (Arc<FakeTracker>, ManualClock) {
    (FakeTracker::new(), ManualClock::new())
}

fn snapshot() -> SessionSnapshot {
    SessionSnapshot {
        state: SessionState::Idle,
        uploaded: 0,
        downloaded: 0,
        left: 0,
        total_size: 0,
        upload_rate: 0,
        download_rate: 0,
        actual_upload_rate: 0,
        actual_download_rate: 0,
        seeders: None,
        leechers: None,
        interval: 0,
        elapsed: Duration::ZERO,
        until_next_announce: Duration::ZERO,
        until_manual_announce: Duration::ZERO,
        port: 0,
        last_error: None,
        stop_condition_met: false,
        prior_uploaded: 0,
        prior_downloaded: 0,
    }
}

#[tokio::test]
async fn start_announces_started_and_becomes_running() {
    let (tracker, clock) = setup();
    let session = create_session(&tracker, &clock, settings());
    start_and_wait_running(&session).await;
    assert_eq!(session.snapshot().state, SessionState::Running);
    assert_eq!(tracker.events(), ["started"]);
    assert_eq!(param(&tracker.announces()[0], "port"), 51413);
}

#[tokio::test]
async fn counters_advance_every_second() {
    let (tracker, clock) = setup();
    let session = create_session(&tracker, &clock, settings());
    start_and_wait_running(&session).await;
    advance(&session, &clock, 10).await;
    assert_eq!(session.snapshot().uploaded, 16384 * 10);
    assert_eq!(session.snapshot().elapsed, Duration::from_secs(10));
}

#[tokio::test]
async fn announces_again_after_the_interval_with_current_counters() {
    let (tracker, clock) = setup();
    let session = create_session(&tracker, &clock, settings());
    start_and_wait_running(&session).await;
    advance(&session, &clock, 60).await;
    wait_until(|| tracker.announces().len() == 2).await;
    assert_eq!(tracker.events(), ["started", "none"]);
    assert_eq!(param(&tracker.announces()[1], "uploaded"), 16384 * 60);
}

#[tokio::test]
async fn tracker_interval_replaces_the_configured_one_within_bounds() {
    let (tracker, clock) = setup();
    tracker.set_handler(|_| Ok(swarm(5, 5, Some(120))));
    let session = create_session(&tracker, &clock, settings());
    start_and_wait_running(&session).await;
    advance(&session, &clock, 60).await;
    assert_eq!(tracker.announces().len(), 1);
    assert_eq!(session.snapshot().interval, 120);
}

#[tokio::test]
async fn manual_announce_is_sent_at_the_next_tick() {
    let (tracker, clock) = setup();
    let session = create_session(
        &tracker,
        &clock,
        SessionSettings {
            interval: 600,
            ..settings()
        },
    );
    start_and_wait_running(&session).await;
    advance(&session, &clock, 60).await;
    assert!(session.request_announce());
    advance(&session, &clock, 1).await;
    wait_until(|| tracker.announces().len() == 2).await;
    assert_eq!(tracker.events()[1], "none");
}

#[tokio::test]
async fn manual_announce_is_refused_during_the_first_minute_after_an_announce() {
    let (tracker, clock) = setup();
    let session = create_session(
        &tracker,
        &clock,
        SessionSettings {
            interval: 600,
            ..settings()
        },
    );
    start_and_wait_running(&session).await;
    advance(&session, &clock, 30).await;
    assert!(!session.request_announce());
    advance(&session, &clock, 5).await;
    assert_eq!(tracker.announces().len(), 1);
    assert_eq!(session.manual_announce_wait(), Duration::from_secs(25));
    assert_eq!(session.snapshot().until_manual_announce, Duration::from_secs(25));
}

#[tokio::test]
async fn the_wait_counts_down_and_manual_announce_opens_after_a_minute() {
    let (tracker, clock) = setup();
    let session = create_session(
        &tracker,
        &clock,
        SessionSettings {
            interval: 600,
            ..settings()
        },
    );
    start_and_wait_running(&session).await;
    assert_eq!(session.snapshot().until_manual_announce, Duration::from_secs(60));
    advance(&session, &clock, 59).await;
    assert_eq!(session.snapshot().until_manual_announce, Duration::from_secs(1));
    advance(&session, &clock, 1).await;
    assert_eq!(session.snapshot().until_manual_announce, Duration::ZERO);
    assert!(session.request_announce());
}

#[tokio::test]
async fn an_announce_of_any_kind_restarts_the_wait() {
    let (tracker, clock) = setup();
    let session = create_session(
        &tracker,
        &clock,
        SessionSettings {
            interval: 600,
            ..settings()
        },
    );
    start_and_wait_running(&session).await;
    advance(&session, &clock, 60).await;
    assert!(session.request_announce());
    advance(&session, &clock, 1).await;
    wait_until(|| tracker.announces().len() == 2).await;
    assert!(!session.request_announce());
    assert!(session.snapshot().until_manual_announce > Duration::from_secs(55));
}

#[tokio::test]
async fn the_minimum_interval_of_the_tracker_is_respected() {
    let (tracker, clock) = setup();
    tracker.set_handler(|_| Ok(reply(&[("interval", int(600)), ("min interval", int(300))])));
    let session = create_session(
        &tracker,
        &clock,
        SessionSettings {
            interval: 600,
            ..settings()
        },
    );
    start_and_wait_running(&session).await;
    advance(&session, &clock, 120).await;
    assert!(!session.request_announce());
    assert_eq!(session.manual_announce_wait(), Duration::from_secs(180));
    advance(&session, &clock, 180).await;
    assert!(session.request_announce());
}

#[tokio::test]
async fn a_failed_announce_also_restarts_the_wait() {
    let (tracker, clock) = setup();
    tracker.set_handler(|_| Err(TrackerError::new("down")));
    let session = create_session(
        &tracker,
        &clock,
        SessionSettings {
            interval: 600,
            ..settings()
        },
    );
    start_and_wait_running(&session).await;
    advance(&session, &clock, 10).await;
    assert!(!session.request_announce());
    assert_eq!(session.manual_announce_wait(), Duration::from_secs(50));
}

#[tokio::test]
async fn stops_once_the_ratio_over_all_runs_is_reached() {
    let (tracker, clock) = setup();
    let session = create_session(
        &tracker,
        &clock,
        SessionSettings {
            upload_rate: 50_000,
            prior_uploaded: 900_000,
            stop_condition: StopCondition {
                kind: StopKind::RatioAbove,
                value: 1.0,
            },
            ..settings()
        },
    );
    start_and_wait_running(&session).await;
    advance(&session, &clock, 1).await;
    assert_eq!(session.snapshot().state, SessionState::Running);
    clock.advance(Duration::from_secs(1));
    wait_until(|| session.snapshot().state == SessionState::Stopped).await;
    let snapshot = session.snapshot();
    assert!(snapshot.stop_condition_met);
    assert_eq!(snapshot.all_time_uploaded(), 1_000_000);
    assert_eq!(snapshot.all_time_ratio(), Some(1.0));
    assert_eq!(tracker.events().last().unwrap(), "stopped");
}

#[test]
fn the_ratio_over_all_runs_adds_the_earlier_runs() {
    let snapshot = SessionSnapshot {
        total_size: 400 * 1024,
        uploaded: 200 * 1024,
        prior_uploaded: 600 * 1024,
        ..snapshot()
    };
    assert_eq!(snapshot.all_time_ratio(), Some(2.0));
    assert_eq!(snapshot.ratio(), Some(0.5));
    assert!(
        !StopCondition {
            kind: StopKind::RatioAbove,
            value: 0.0
        }
        .is_met(&snapshot)
    );
    assert!(
        StopCondition {
            kind: StopKind::RatioAbove,
            value: 2.0
        }
        .is_met(&snapshot)
    );
}

#[tokio::test]
async fn stop_sends_the_stopped_event() {
    let (tracker, clock) = setup();
    let session = create_session(&tracker, &clock, settings());
    start_and_wait_running(&session).await;
    session.stop().await;
    assert_eq!(session.snapshot().state, SessionState::Stopped);
    assert_eq!(tracker.events(), ["started", "stopped"]);
}

#[tokio::test]
async fn completed_is_announced_once_when_the_download_finishes() {
    let (tracker, clock) = setup();
    let session = SessionBuilder::new(1000).build(
        &tracker,
        &clock,
        SessionSettings {
            initial_percent_complete: 0.0,
            download_rate: 600,
            ..settings()
        },
    );
    start_and_wait_running(&session).await;
    advance(&session, &clock, 5).await;
    wait_until(|| tracker.announces().len() >= 2).await;
    assert_eq!(tracker.events(), ["started", "completed"]);
    assert_eq!(session.snapshot().left, 0);
    assert!((session.snapshot().percent_complete() - 100.0).abs() < f64::EPSILON);
}

#[tokio::test]
async fn tracker_failure_faults_the_session_without_a_stopped_announce() {
    let (tracker, clock) = setup();
    tracker.set_handler(|_| Ok(reply(&[("failure reason", text("not registered"))])));
    let session = create_session(&tracker, &clock, settings());
    start_and_wait_running(&session).await;
    assert_eq!(session.snapshot().state, SessionState::Faulted);
    assert_eq!(session.snapshot().last_error.as_deref(), Some("not registered"));
    assert_eq!(tracker.events(), ["started"]);
}

#[tokio::test]
async fn tracker_failure_can_be_ignored() {
    let (tracker, clock) = setup();
    tracker.set_handler(|_| Ok(reply(&[("failure reason", text("busy"))])));
    let session = create_session(
        &tracker,
        &clock,
        SessionSettings {
            ignore_tracker_failure: true,
            ..settings()
        },
    );
    start_and_wait_running(&session).await;
    assert_eq!(session.snapshot().state, SessionState::Running);
    assert_eq!(session.snapshot().last_error.as_deref(), Some("busy"));
}

#[tokio::test]
async fn network_errors_do_not_end_the_session_and_nothing_is_counted_before_an_answer() {
    let (tracker, clock) = setup();
    tracker.set_handler(|_| Err(TrackerError::new("unreachable")));
    let session = create_session(&tracker, &clock, settings());
    start_and_wait_running(&session).await;
    advance(&session, &clock, 3).await;
    assert_eq!(session.snapshot().state, SessionState::Running);
    assert_eq!(session.snapshot().last_error.as_deref(), Some("unreachable"));
    assert_eq!(session.snapshot().uploaded, 0);
}

#[tokio::test]
async fn a_failed_start_is_retried_after_a_minute_with_the_started_event() {
    let (tracker, clock) = setup();
    let down = Arc::new(AtomicBool::new(true));
    let flag = down.clone();
    tracker.set_handler(move |_| {
        if flag.load(Ordering::SeqCst) {
            Err(TrackerError::new("down"))
        } else {
            Ok(BDict::new())
        }
    });
    let session = create_session(
        &tracker,
        &clock,
        SessionSettings {
            interval: 120,
            ..settings()
        },
    );
    start_and_wait_running(&session).await;
    down.store(false, Ordering::SeqCst);
    advance(&session, &clock, 59).await;
    assert_eq!(tracker.announces().len(), 1);
    advance(&session, &clock, 1).await;
    wait_until(|| tracker.announces().len() == 2).await;
    assert_eq!(tracker.events(), ["started", "started"]);
    assert_eq!(session.snapshot().last_error, None);
    advance(&session, &clock, 120).await;
    wait_until(|| tracker.announces().len() == 3).await;
    assert_eq!(tracker.events()[2], "none");
}

#[tokio::test]
async fn a_tracker_error_that_is_ignored_is_retried_after_a_minute() {
    let (tracker, clock) = setup();
    tracker.set_handler(|_| Ok(reply(&[("failure reason", text("busy"))])));
    let session = create_session(
        &tracker,
        &clock,
        SessionSettings {
            interval: 600,
            ignore_tracker_failure: true,
            ..settings()
        },
    );
    start_and_wait_running(&session).await;
    advance(&session, &clock, 60).await;
    wait_until(|| tracker.announces().len() == 2).await;
    assert_eq!(tracker.events(), ["started", "started"]);
}

#[tokio::test]
async fn upload_pauses_without_leechers_and_resumes_when_they_return() {
    let (tracker, clock) = setup();
    let leechers = Arc::new(AtomicI64::new(0));
    let count = leechers.clone();
    tracker.set_handler(move |_| Ok(swarm(4, count.load(Ordering::SeqCst), None)));
    let session = create_session(&tracker, &clock, settings());
    start_and_wait_running(&session).await;
    advance(&session, &clock, 30).await;
    assert_eq!(session.snapshot().uploaded, 0);
    leechers.store(3, Ordering::SeqCst);
    advance(&session, &clock, 30).await;
    wait_until(|| tracker.announces().len() == 2).await;
    advance(&session, &clock, 10).await;
    assert!(session.snapshot().uploaded > 0);
    assert_eq!(session.snapshot().leechers, Some(3));
}

#[tokio::test]
async fn scrape_fills_the_swarm_when_the_announce_has_no_counts() {
    let (tracker, clock) = setup();
    let hash = create_torrent(1_000_000, &[]).info_hash;
    tracker.set_handler(move |url| {
        if is_scrape(url.as_str()) {
            let entry = reply(&[("complete", int(9)), ("incomplete", int(2)), ("downloaded", int(40))]);
            let mut files = BDict::new();
            files.insert(hash.to_vec(), BValue::Dict(entry));
            Ok(reply(&[("files", BValue::Dict(files))]))
        } else {
            Ok(BDict::new())
        }
    });
    let session = create_session(
        &tracker,
        &clock,
        SessionSettings {
            request_scrape: true,
            ..settings()
        },
    );
    start_and_wait_running(&session).await;
    assert_eq!(session.snapshot().seeders, Some(9));
    assert_eq!(session.snapshot().leechers, Some(2));
    assert!(tracker.requests().iter().any(|url| is_scrape(url)));
}

#[tokio::test]
async fn stop_condition_ends_the_session_by_itself() {
    let (tracker, clock) = setup();
    let session = create_session(
        &tracker,
        &clock,
        SessionSettings {
            stop_condition: StopCondition {
                kind: StopKind::AfterSeconds,
                value: 5.0,
            },
            ..settings()
        },
    );
    start_and_wait_running(&session).await;
    advance(&session, &clock, 5).await;
    wait_until(|| session.snapshot().state == SessionState::Stopped).await;
    assert_eq!(tracker.events(), ["started", "stopped"]);
}

#[tokio::test]
async fn uploaded_condition_stops_once_exceeded() {
    let (tracker, clock) = setup();
    let session = create_session(
        &tracker,
        &clock,
        SessionSettings {
            upload_rate: 512 * 1024,
            stop_condition: StopCondition {
                kind: StopKind::UploadedAboveMiB,
                value: 1.0,
            },
            ..settings()
        },
    );
    start_and_wait_running(&session).await;
    advance(&session, &clock, 3).await;
    wait_until(|| session.snapshot().state == SessionState::Stopped).await;
    assert_eq!(tracker.events().last().unwrap(), "stopped");
}

#[tokio::test]
async fn upload_variation_is_applied_every_second_within_its_range() {
    let (tracker, clock) = setup();
    let session = create_session(
        &tracker,
        &clock,
        SessionSettings {
            upload_rate: 1000 * 1024,
            upload_jitter: Some(RateJitter::new(100, 1000)),
            ..settings()
        },
    );
    start_and_wait_running(&session).await;
    let mut deltas = Vec::new();
    let mut previous = session.snapshot().uploaded;
    for _ in 0..20 {
        advance(&session, &clock, 1).await;
        let delta = session.snapshot().uploaded - previous;
        assert_eq!(delta, session.snapshot().actual_upload_rate);
        deltas.push(delta);
        previous = session.snapshot().uploaded;
    }
    assert!(deltas.iter().all(|d| (1100 * 1024..=1999 * 1024).contains(d)));
    deltas.sort_unstable();
    deltas.dedup();
    assert!(
        deltas.len() > 5,
        "the uploaded amount should differ from one second to the next"
    );
}

#[tokio::test]
async fn rates_can_be_changed_while_running() {
    let (tracker, clock) = setup();
    let session = create_session(&tracker, &clock, settings());
    start_and_wait_running(&session).await;
    session.set_rates(1000, 0);
    advance(&session, &clock, 2).await;
    assert_eq!(session.snapshot().uploaded, 2000);
    assert_eq!(session.snapshot().upload_rate, 1000);
}

#[tokio::test]
async fn snapshots_are_published_to_subscribers() {
    let (tracker, clock) = setup();
    let states = Arc::new(Mutex::new(Vec::new()));
    let session = create_session(&tracker, &clock, settings());
    let seen = states.clone();
    session.subscribe(Box::new(move |snapshot| {
        let mut states = seen.lock().unwrap();
        if states.last() != Some(&snapshot.state) {
            states.push(snapshot.state);
        }
    }));
    start_and_wait_running(&session).await;
    session.stop().await;
    assert_eq!(
        *states.lock().unwrap(),
        [
            SessionState::Starting,
            SessionState::Running,
            SessionState::Stopping,
            SessionState::Stopped
        ]
    );
}

#[tokio::test]
async fn a_session_cannot_be_started_twice() {
    let (tracker, clock) = setup();
    let session = create_session(&tracker, &clock, settings());
    start_and_wait_running(&session).await;
    assert!(session.start().is_err());
}

#[tokio::test]
async fn stop_before_start_is_harmless() {
    let (tracker, clock) = setup();
    let session = create_session(&tracker, &clock, settings());
    tokio::time::timeout(Duration::from_millis(100), session.stop())
        .await
        .unwrap();
}

#[test]
fn swarm_conditions() {
    let cases = [
        (StopKind::SeedersBelow, 10.0, true),
        (StopKind::SeedersBelow, 2.0, false),
        (StopKind::LeechersBelow, 10.0, true),
        (StopKind::LeechersBelow, 5.0, false),
        (StopKind::LeechersPerSeederBelow, 2.0, true),
        (StopKind::LeechersPerSeederBelow, 0.5, false),
        (StopKind::Never, 0.0, false),
    ];
    let snapshot = SessionSnapshot {
        seeders: Some(3),
        leechers: Some(5),
        ..snapshot()
    };
    for (kind, value, expected) in cases {
        assert_eq!(
            StopCondition { kind, value }.is_met(&snapshot),
            expected,
            "{kind} {value}"
        );
    }
}

#[test]
fn swarm_conditions_wait_for_known_counts() {
    let unknown = snapshot();
    assert!(
        !StopCondition {
            kind: StopKind::SeedersBelow,
            value: 10.0
        }
        .is_met(&unknown)
    );
    assert!(
        !StopCondition {
            kind: StopKind::LeechersPerSeederBelow,
            value: 10.0
        }
        .is_met(&unknown)
    );
}

#[test]
fn ratio_is_hidden_until_enough_has_been_downloaded() {
    assert_eq!(
        SessionSnapshot {
            downloaded: 50 * 1024,
            uploaded: 1,
            ..snapshot()
        }
        .ratio(),
        None
    );
    assert_eq!(
        SessionSnapshot {
            downloaded: 200 * 1024,
            uploaded: 500 * 1024,
            ..snapshot()
        }
        .ratio(),
        Some(2.5)
    );
}

#[test]
fn ratio_of_an_already_complete_torrent_uses_its_size() {
    assert_eq!(
        SessionSnapshot {
            total_size: 400 * 1024,
            uploaded: 1000 * 1024,
            ..snapshot()
        }
        .ratio(),
        Some(2.5)
    );
    assert_eq!(
        SessionSnapshot {
            total_size: 50 * 1024,
            uploaded: 1,
            ..snapshot()
        }
        .ratio(),
        None
    );
}

#[tokio::test]
async fn a_partly_complete_torrent_announces_what_is_missing_and_only_the_session_download() {
    let (tracker, clock) = setup();
    let session = create_session(
        &tracker,
        &clock,
        SessionSettings {
            initial_percent_complete: 25.0,
            download_rate: 1000,
            interval: 60,
            ..settings()
        },
    );
    start_and_wait_running(&session).await;
    advance(&session, &clock, 60).await;
    wait_until(|| tracker.announces().len() == 2).await;
    let announces = tracker.announces();
    // 25 % of 1 000 000 bytes holds 15 whole pieces of 16 KiB: only those count as done.
    assert_eq!(param(&announces[0], "downloaded"), 0);
    assert_eq!(param(&announces[0], "left"), 1_000_000 - 15 * 16384);
    assert_eq!(param(&announces[1], "downloaded") % 16384, 0);
    assert_eq!(param(&announces[1], "left") % 16384, 1_000_000 % 16384);
    assert!(param(&announces[1], "left") < param(&announces[0], "left"));
}

#[tokio::test]
async fn a_complete_torrent_announces_nothing_downloaded_and_nothing_left() {
    let (tracker, clock) = setup();
    let session = create_session(&tracker, &clock, settings());
    start_and_wait_running(&session).await;
    let announces = tracker.announces();
    assert_eq!(announces.len(), 1);
    assert_eq!(param(&announces[0], "downloaded"), 0);
    assert_eq!(param(&announces[0], "left"), 0);
}
