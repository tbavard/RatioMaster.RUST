#[path = "support/session_kit.rs"]
mod kit;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use kit::{
    FakeTracker, ListLog, SessionBuilder, advance, create_torrent, int, reply, start_and_wait_running, text, wait_until,
};
use ratiomaster_core::bencode::BDict;
use ratiomaster_core::clients::{ClientIdentity, ClientProfile};
use ratiomaster_core::engine::{LogLevel, ManualClock, RatioSession, SessionSettings, SessionState};
use ratiomaster_core::tracker::TrackerError;
use rstest::rstest;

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

fn create(
    tracker: &Arc<FakeTracker>,
    clock: &ManualClock,
    settings: SessionSettings,
    extra: &[&str],
) -> Arc<RatioSession> {
    let mut builder = SessionBuilder::new(1_000_000);
    builder.torrent = create_torrent(1_000_000, extra);
    builder.build(tracker, clock, settings)
}

fn swarm(seeders: i64, leechers: i64, interval: Option<i64>) -> BDict {
    let mut dict = reply(&[("complete", int(seeders)), ("incomplete", int(leechers))]);
    if let Some(value) = interval {
        dict.insert("interval", int(value));
    }
    dict
}

#[tokio::test]
async fn an_unexpected_error_faults_the_session_instead_of_dying_silently() {
    let (tracker, clock) = (FakeTracker::new(), ManualClock::new());
    tracker.set_handler(|_| panic!("unexpected"));
    let log = Arc::new(ListLog::default());
    let mut builder = SessionBuilder::new(1_000_000);
    builder.log = log.clone();
    let session = builder.build(&tracker, &clock, settings());
    start_and_wait_running(&session).await;
    assert_eq!(session.snapshot().state, SessionState::Faulted);
    assert_eq!(session.snapshot().last_error.as_deref(), Some("unexpected"));
    assert!(log.messages().contains(&(
        LogLevel::Error,
        "The session stopped because of an unexpected error: unexpected".to_owned()
    )));
    session.stop().await;
}

#[tokio::test]
async fn a_subscriber_that_panics_does_not_break_the_session() {
    let (tracker, clock) = (FakeTracker::new(), ManualClock::new());
    let healthy = Arc::new(AtomicUsize::new(0));
    let log = Arc::new(ListLog::default());
    let mut builder = SessionBuilder::new(1_000_000);
    builder.log = log.clone();
    let session = builder.build(&tracker, &clock, settings());
    session.subscribe(Box::new(|_| panic!("bad subscriber")));
    let count = healthy.clone();
    session.subscribe(Box::new(move |_| {
        count.fetch_add(1, Ordering::SeqCst);
    }));
    start_and_wait_running(&session).await;
    advance(&session, &clock, 3).await;
    assert_eq!(session.snapshot().state, SessionState::Running);
    assert!(healthy.load(Ordering::SeqCst) > 3);
    assert!(
        log.messages()
            .iter()
            .any(|(_, m)| m == "A listener of the session failed: bad subscriber")
    );
}

#[rstest]
#[case(70000)]
#[case(-5)]
fn an_impossible_port_is_replaced_by_a_random_one(#[case] port: i32) {
    let (tracker, clock) = (FakeTracker::new(), ManualClock::new());
    let session = create(&tracker, &clock, SessionSettings { port, ..settings() }, &[]);
    assert!((1025..=65534).contains(&session.snapshot().port));
}

#[tokio::test]
async fn an_invalid_local_address_does_not_prevent_the_announce() {
    let (tracker, clock) = (FakeTracker::new(), ManualClock::new());
    let mut builder = SessionBuilder::new(1_000_000);
    builder.profile = ClientProfile {
        name: "x".into(),
        query: "info_hash={infohash}&ip={localip}{event}".into(),
        ..ClientProfile::default()
    };
    builder.identity = ClientIdentity {
        peer_id: "a".into(),
        key: "b".into(),
    };
    let session = builder.build(
        &tracker,
        &clock,
        SessionSettings {
            local_ip: "not an address with spaces".into(),
            ..settings()
        },
    );
    start_and_wait_running(&session).await;
    assert_eq!(session.snapshot().state, SessionState::Running);
    let announces = tracker.announces();
    assert_eq!(announces.len(), 1);
    assert!(announces[0].contains("ip=127.0.0.1"));
}

#[tokio::test]
async fn a_refusal_after_a_working_start_is_retried_before_the_session_gives_up() {
    let (tracker, clock) = (FakeTracker::new(), ManualClock::new());
    let refuse = Arc::new(AtomicBool::new(false));
    let flag = refuse.clone();
    tracker.set_handler(move |_| {
        if flag.load(Ordering::SeqCst) {
            Ok(reply(&[("failure reason", text("overloaded")), ("retry in", int(1))]))
        } else {
            Ok(BDict::new())
        }
    });
    let session = create(&tracker, &clock, settings(), &[]);
    start_and_wait_running(&session).await;
    refuse.store(true, Ordering::SeqCst);
    for attempt in 1..=4 {
        advance(&session, &clock, 60).await;
        wait_until(|| tracker.announces().len() == 1 + attempt).await;
        assert_eq!(session.snapshot().state, SessionState::Running);
    }
    advance(&session, &clock, 60).await;
    wait_until(|| session.snapshot().state == SessionState::Faulted).await;
    assert_eq!(session.snapshot().last_error.as_deref(), Some("overloaded"));
}

#[tokio::test]
async fn a_success_resets_the_count_of_refusals() {
    let (tracker, clock) = (FakeTracker::new(), ManualClock::new());
    let refuse = Arc::new(AtomicBool::new(false));
    let flag = refuse.clone();
    tracker.set_handler(move |_| {
        if flag.load(Ordering::SeqCst) {
            Ok(reply(&[("failure reason", text("busy"))]))
        } else {
            Ok(BDict::new())
        }
    });
    let session = create(&tracker, &clock, settings(), &[]);
    start_and_wait_running(&session).await;
    for _ in 0..3 {
        refuse.store(true, Ordering::SeqCst);
        for _ in 0..3 {
            advance(&session, &clock, 60).await;
        }
        refuse.store(false, Ordering::SeqCst);
        advance(&session, &clock, 60).await;
    }
    assert_eq!(session.snapshot().state, SessionState::Running);
}

#[tokio::test]
async fn a_long_stall_credits_only_a_few_seconds_of_transfer() {
    let (tracker, clock) = (FakeTracker::new(), ManualClock::new());
    let session = create(
        &tracker,
        &clock,
        SessionSettings {
            interval: 7200,
            ..settings()
        },
        &[],
    );
    start_and_wait_running(&session).await;
    clock.advance(Duration::from_secs(3600));
    wait_until(|| session.snapshot().elapsed >= Duration::from_secs(3600)).await;
    assert_eq!(session.snapshot().uploaded, 16384 * 5);
    assert_eq!(session.snapshot().elapsed, Duration::from_secs(3600));
}

#[rstest]
#[case(7200, 7200)]
#[case(100_000, 14400)]
#[case(10, 60)]
#[tokio::test]
async fn the_interval_asked_by_the_tracker_is_honored_within_bounds(#[case] asked: i64, #[case] expected: i32) {
    let (tracker, clock) = (FakeTracker::new(), ManualClock::new());
    tracker.set_handler(move |_| Ok(swarm(1, 1, Some(asked))));
    let session = create(&tracker, &clock, settings(), &[]);
    start_and_wait_running(&session).await;
    assert_eq!(session.snapshot().interval, expected);
}

#[tokio::test]
async fn while_leeching_our_own_peer_is_not_taken_for_a_leecher() {
    let (tracker, clock) = (FakeTracker::new(), ManualClock::new());
    tracker.set_handler(|_| Ok(swarm(3, 1, None)));
    let session = create(
        &tracker,
        &clock,
        SessionSettings {
            initial_percent_complete: 0.0,
            download_rate: 1000,
            ..settings()
        },
        &[],
    );
    start_and_wait_running(&session).await;
    advance(&session, &clock, 5).await;
    assert_eq!(session.snapshot().uploaded, 0);
}

#[tokio::test]
async fn while_leeching_a_second_leecher_keeps_the_upload_going() {
    let (tracker, clock) = (FakeTracker::new(), ManualClock::new());
    tracker.set_handler(|_| Ok(swarm(3, 2, None)));
    let session = create(
        &tracker,
        &clock,
        SessionSettings {
            initial_percent_complete: 50.0,
            download_rate: 1000,
            ..settings()
        },
        &[],
    );
    start_and_wait_running(&session).await;
    advance(&session, &clock, 5).await;
    assert_eq!(session.snapshot().uploaded, 16384 * 5);
}

#[tokio::test]
async fn when_a_tracker_does_not_answer_the_next_attempt_goes_to_the_next_tracker() {
    let (tracker, clock) = (FakeTracker::new(), ManualClock::new());
    tracker.set_handler(|url| {
        if url.host() == "t.example" {
            Err(TrackerError::new("down"))
        } else {
            Ok(BDict::new())
        }
    });
    let session = create(
        &tracker,
        &clock,
        SessionSettings {
            interval: 120,
            ..settings()
        },
        &["http://u.example/announce"],
    );
    start_and_wait_running(&session).await;
    advance(&session, &clock, 60).await;
    wait_until(|| tracker.announces().len() == 2).await;
    assert_eq!(tracker.hosts(), ["t.example", "u.example"]);
    assert_eq!(tracker.events(), ["started", "started"]);
    advance(&session, &clock, 120).await;
    wait_until(|| tracker.announces().len() == 3).await;
    assert_eq!(tracker.hosts()[2], "u.example");
    assert_eq!(session.snapshot().last_error, None);
}

#[tokio::test]
async fn a_single_tracker_is_retried_not_skipped() {
    let (tracker, clock) = (FakeTracker::new(), ManualClock::new());
    tracker.set_handler(|_| Err(TrackerError::new("down")));
    let session = create(
        &tracker,
        &clock,
        SessionSettings {
            interval: 120,
            ..settings()
        },
        &[],
    );
    start_and_wait_running(&session).await;
    advance(&session, &clock, 60).await;
    wait_until(|| tracker.announces().len() == 2).await;
    assert!(tracker.hosts().iter().all(|h| h == "t.example"));
}

fn log_session(tracker: &Arc<FakeTracker>, clock: &ManualClock, log: &Arc<ListLog>) -> Arc<RatioSession> {
    let mut builder = SessionBuilder::new(5_000_000_000);
    builder.log = log.clone();
    builder.build(tracker, clock, settings())
}

fn lines(log: &ListLog, prefix: &str) -> Vec<String> {
    log.messages()
        .into_iter()
        .map(|(_, m)| m)
        .filter(|m| m.starts_with(prefix))
        .collect()
}

#[tokio::test]
async fn a_successful_announce_reports_the_counters_the_swarm_and_the_next_announce() {
    let (tracker, clock, log) = (FakeTracker::new(), ManualClock::new(), Arc::new(ListLog::default()));
    tracker.set_handler(|_| Ok(swarm(1234, 56, None)));
    let session = log_session(&tracker, &clock, &log);
    start_and_wait_running(&session).await;
    assert_eq!(
        lines(&log, "Announce (started)"),
        [
            "Announce (started) ok \u{b7} uploaded 0 B \u{b7} downloaded 0 B \u{b7} 1234 seeders / 56 leechers \u{b7} next in 01:00"
        ]
    );
}

#[tokio::test]
async fn a_regular_announce_is_called_regular_and_shows_the_uploaded_amount() {
    let (tracker, clock, log) = (FakeTracker::new(), ManualClock::new(), Arc::new(ListLog::default()));
    tracker.set_handler(|_| Ok(swarm(2, 1, None)));
    let session = log_session(&tracker, &clock, &log);
    start_and_wait_running(&session).await;
    advance(&session, &clock, 60).await;
    wait_until(|| !lines(&log, "Announce (regular)").is_empty()).await;
    let line = &lines(&log, "Announce (regular)")[0];
    assert!(line.contains("uploaded 960 KiB"), "{line}");
    assert!(!line.contains("None"));
}

#[tokio::test]
async fn the_swarm_is_left_out_when_the_tracker_does_not_tell() {
    let (tracker, clock, log) = (FakeTracker::new(), ManualClock::new(), Arc::new(ListLog::default()));
    let session = log_session(&tracker, &clock, &log);
    start_and_wait_running(&session).await;
    assert!(!lines(&log, "Announce (started)")[0].contains("seeders"));
}

#[tokio::test]
async fn stopping_reports_a_stopped_announce_without_a_next_announce() {
    let (tracker, clock, log) = (FakeTracker::new(), ManualClock::new(), Arc::new(ListLog::default()));
    tracker.set_handler(|_| Ok(swarm(5, 5, None)));
    let session = log_session(&tracker, &clock, &log);
    start_and_wait_running(&session).await;
    session.stop().await;
    let stopped = lines(&log, "Announce (stopped)");
    assert_eq!(stopped.len(), 1);
    assert!(!stopped[0].contains("next in"));
}

#[tokio::test]
async fn a_network_failure_names_the_announce_and_is_a_warning() {
    let (tracker, clock, log) = (FakeTracker::new(), ManualClock::new(), Arc::new(ListLog::default()));
    tracker.set_handler(|_| Err(TrackerError::new("unreachable")));
    let session = log_session(&tracker, &clock, &log);
    start_and_wait_running(&session).await;
    let warnings: Vec<_> = log
        .messages()
        .into_iter()
        .filter(|(l, _)| *l == LogLevel::Warning)
        .map(|(_, m)| m)
        .collect();
    assert_eq!(warnings, ["Announce (started) failed: unreachable"]);
    assert!(!log.messages().iter().any(|(_, m)| m.contains(" ok ")));
    assert!(log.messages().iter().any(|(_, m)| m == "Next attempt in 01:00"));
}

#[tokio::test]
async fn a_refusal_quotes_the_reason_of_the_tracker() {
    let (tracker, clock, log) = (FakeTracker::new(), ManualClock::new(), Arc::new(ListLog::default()));
    tracker.set_handler(|_| Ok(reply(&[("failure reason", text("Torrent is not registered"))])));
    let session = log_session(&tracker, &clock, &log);
    start_and_wait_running(&session).await;
    let warnings: Vec<_> = log
        .messages()
        .into_iter()
        .filter(|(l, _)| *l == LogLevel::Warning)
        .map(|(_, m)| m)
        .collect();
    assert_eq!(
        warnings,
        ["Announce (started) refused by the tracker: Torrent is not registered"]
    );
}

#[tokio::test]
async fn a_long_interval_is_written_with_hours() {
    let (tracker, clock, log) = (FakeTracker::new(), ManualClock::new(), Arc::new(ListLog::default()));
    tracker.set_handler(|_| Ok(reply(&[("interval", int(3600))])));
    let session = log_session(&tracker, &clock, &log);
    start_and_wait_running(&session).await;
    assert!(lines(&log, "Announce (started)")[0].ends_with("next in 1:00:00"));
}

#[tokio::test]
async fn the_peer_listener_answers_while_the_session_runs() {
    let (tracker, clock, log) = (FakeTracker::new(), ManualClock::new(), Arc::new(ListLog::default()));
    let mut builder = SessionBuilder::new(1_000_000);
    builder.log = log.clone();
    let listeners = builder.listeners.clone();
    let session = builder.build(
        &tracker,
        &clock,
        SessionSettings {
            port: 0,
            listen_for_peers: true,
            ..settings()
        },
    );
    start_and_wait_running(&session).await;
    let port = session.snapshot().port;
    assert!(listeners.is_listening(port) || log.messages().iter().any(|(_, m)| m.contains("already in use")));
    session.stop().await;
    assert!(!listeners.is_listening(port));
}
