#![allow(dead_code)]

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rand::SeedableRng;
use rand::rngs::StdRng;
use ratiomaster_core::bencode::{BDict, BValue};
use ratiomaster_core::clients::{ClientIdentity, ClientProfile};
use ratiomaster_core::engine::{
    LogLevel, LogSink, ManualClock, NullLog, RatioSession, SessionParts, SessionSettings, SessionState,
};
use ratiomaster_core::net::peer_listener::PeerListenerRegistry;
use ratiomaster_core::torrent::TorrentMetadata;
use ratiomaster_core::tracker::{TrackerClient, TrackerError, TrackerFuture};
use ratiomaster_core::tracker_url::TrackerUrl;
use regex::Regex;

type Handler = Box<dyn Fn(&TrackerUrl) -> Result<BDict, TrackerError> + Send + Sync>;

/// Answers with its handler and records every request once the handler has run, even when it panics.
pub struct FakeTracker {
    handler: Mutex<Handler>,
    requests: Mutex<Vec<String>>,
}

struct Record<'a> {
    tracker: &'a FakeTracker,
    url: String,
}

impl Drop for Record<'_> {
    fn drop(&mut self) {
        self.tracker
            .requests
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(self.url.clone());
    }
}

impl FakeTracker {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            handler: Mutex::new(Box::new(|_| Ok(BDict::new()))),
            requests: Mutex::new(Vec::new()),
        })
    }

    pub fn set_handler(&self, handler: impl Fn(&TrackerUrl) -> Result<BDict, TrackerError> + Send + Sync + 'static) {
        *self.handler.lock().unwrap() = Box::new(handler);
    }

    pub fn requests(&self) -> Vec<String> {
        self.requests
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    pub fn announces(&self) -> Vec<String> {
        self.requests().into_iter().filter(|url| !is_scrape(url)).collect()
    }

    pub fn events(&self) -> Vec<String> {
        self.announces().iter().map(|url| event_of(url)).collect()
    }

    pub fn hosts(&self) -> Vec<String> {
        self.announces()
            .iter()
            .map(|url| TrackerUrl::parse(url).unwrap().host())
            .collect()
    }
}

impl TrackerClient for FakeTracker {
    fn request<'a>(&'a self, url: &'a TrackerUrl, _profile: &'a ClientProfile) -> TrackerFuture<'a> {
        let _record = Record {
            tracker: self,
            url: url.as_str().to_owned(),
        };
        let result = (self.handler.lock().unwrap_or_else(std::sync::PoisonError::into_inner))(url);
        Box::pin(async move { result })
    }
}

pub fn is_scrape(url: &str) -> bool {
    TrackerUrl::parse(url).unwrap().path().ends_with("/scrape")
}

pub fn event_of(url: &str) -> String {
    Regex::new(r"event=([A-Za-z0-9_]+)")
        .unwrap()
        .captures(url)
        .map_or("none".into(), |c| c[1].to_owned())
}

pub fn param(url: &str, name: &str) -> i64 {
    let pattern = Regex::new(&format!(r"[?&]{name}=([0-9]+)")).unwrap();
    pattern.captures(url).unwrap()[1].parse().unwrap()
}

pub fn reply(entries: &[(&str, BValue)]) -> BDict {
    let mut dict = BDict::new();
    for (key, value) in entries {
        dict.insert(key.as_bytes(), value.clone());
    }
    dict
}

pub fn int(value: i64) -> BValue {
    BValue::Integer(value)
}

pub fn text(value: &str) -> BValue {
    BValue::from(value)
}

pub fn profile() -> ClientProfile {
    ClientProfile {
        name: "Test 1.0".into(),
        def_num_want: 50,
        query: "info_hash={infohash}&peer_id={peerid}&port={port}&uploaded={uploaded}&downloaded={downloaded}&left={left}&key={key}&numwant={numwant}{event}".into(),
        ..ClientProfile::default()
    }
}

pub fn create_torrent(length: i64, extra_trackers: &[&str]) -> Arc<TorrentMetadata> {
    let mut info = format!("d6:lengthi{length}e4:name1:a12:piece lengthi16384e6:pieces20:").into_bytes();
    info.extend_from_slice(&[0; 20]);
    info.push(b'e');
    let announce_list = if extra_trackers.is_empty() {
        String::new()
    } else {
        let tiers: String = std::iter::once("http://t.example/announce")
            .chain(extra_trackers.iter().copied())
            .map(|url| format!("l{}:{url}e", url.len()))
            .collect();
        format!("13:announce-listl{tiers}e")
    };
    let mut data = format!("d8:announce25:http://t.example/announce{announce_list}4:info").into_bytes();
    data.extend_from_slice(&info);
    data.push(b'e');
    Arc::new(TorrentMetadata::parse(&data).unwrap())
}

pub struct SessionBuilder {
    pub torrent: Arc<TorrentMetadata>,
    pub profile: ClientProfile,
    pub identity: ClientIdentity,
    pub log: Arc<dyn LogSink>,
    pub listeners: PeerListenerRegistry,
}

impl SessionBuilder {
    pub fn new(length: i64) -> Self {
        Self {
            torrent: create_torrent(length, &[]),
            profile: profile(),
            identity: ClientIdentity {
                peer_id: "-TS0100-abc".into(),
                key: "KEY1".into(),
            },
            log: Arc::new(NullLog),
            listeners: PeerListenerRegistry::new(),
        }
    }

    pub fn build(
        self,
        tracker: &Arc<FakeTracker>,
        clock: &ManualClock,
        settings: SessionSettings,
    ) -> Arc<RatioSession> {
        RatioSession::new(SessionParts {
            torrent: self.torrent,
            profile: self.profile,
            identity: self.identity,
            settings,
            tracker: tracker.clone(),
            clock: Arc::new(clock.clone()),
            random: StdRng::seed_from_u64(1),
            log: self.log,
            listeners: self.listeners,
        })
    }
}

pub fn create_session(tracker: &Arc<FakeTracker>, clock: &ManualClock, settings: SessionSettings) -> Arc<RatioSession> {
    SessionBuilder::new(1_000_000).build(tracker, clock, settings)
}

pub async fn wait_until(condition: impl Fn() -> bool) {
    let start = Instant::now();
    let mut polls = 0u32;
    while !condition() {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "Condition was not met in time."
        );
        polls += 1;
        // Yielding first keeps the tests fast; timer sleeps are about 15 ms on Windows.
        if polls < 1000 {
            tokio::task::yield_now().await;
        } else {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    }
}

pub async fn start_and_wait_running(session: &Arc<RatioSession>) {
    session.start().unwrap();
    wait_until(|| {
        matches!(
            session.snapshot().state,
            SessionState::Running | SessionState::Faulted | SessionState::Stopped
        )
    })
    .await;
}

pub async fn advance(session: &Arc<RatioSession>, clock: &ManualClock, seconds: u64) {
    let target = session.snapshot().elapsed + Duration::from_secs(seconds);
    for _ in 0..seconds {
        let expected = session.snapshot().elapsed + Duration::from_secs(1);
        clock.advance(Duration::from_secs(1));
        wait_until(|| session.snapshot().elapsed >= expected).await;
    }
    assert_eq!(session.snapshot().elapsed, target);
}

/// Keeps every message, like the ListLogger of the .NET tests.
#[derive(Default)]
pub struct ListLog {
    pub entries: Mutex<Vec<(LogLevel, String)>>,
}

impl ListLog {
    pub fn messages(&self) -> Vec<(LogLevel, String)> {
        self.entries.lock().unwrap().clone()
    }
}

impl LogSink for ListLog {
    fn enabled(&self, _level: LogLevel) -> bool {
        true
    }

    fn log(&self, level: LogLevel, message: &str) {
        self.entries.lock().unwrap().push((level, message.to_owned()));
    }
}
