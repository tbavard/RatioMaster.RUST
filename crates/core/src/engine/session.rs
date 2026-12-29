//! One run of a torrent: announces to its trackers and makes the counters grow like a real client.

use std::collections::{HashMap, HashSet};
use std::net::IpAddr;
use std::panic::AssertUnwindSafe;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use futures_util::FutureExt;
use rand::rngs::StdRng;
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

use super::clock::{Clock, Ticker};
use super::log::{LogLevel, LogSink};
use super::model::{SessionSettings, SessionSnapshot, SessionState};
use super::transfer::TransferState;
use crate::clients::identity::expand;
use crate::clients::{ClientIdentity, ClientProfile, ports};
use crate::format;
use crate::net::peer_listener::{PeerListenerRegistry, Registration};
use crate::percent;
use crate::torrent::TorrentMetadata;
use crate::tracker::{
    AnnounceEvent, AnnounceParameters, AnnounceResponse, ScrapeResponse, TrackerClient, build_announce, build_scrape,
};
use crate::tracker_url::TrackerUrl;

const MIN_INTERVAL: i32 = 60;
const MAX_INTERVAL: i32 = 3600;
const MAX_TRACKER_INTERVAL: i32 = 4 * 3600;
const TICK: Duration = Duration::from_secs(1);
const STOP_ANNOUNCE_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_CONSECUTIVE_REFUSALS: u32 = 5;
const MAX_CREDITED_STEP: Duration = Duration::from_secs(5);
const RETRY_DELAY_SECONDS: f64 = 60.0;
const MAX_RETRY_DELAY_SECONDS: f64 = 30.0 * 60.0;
const MANUAL_ANNOUNCE_COOLDOWN_SECONDS: f64 = 60.0;

pub type SnapshotCallback = Box<dyn Fn(&SessionSnapshot) + Send + Sync>;

/// Everything a session needs; built by the application from its settings.
pub struct SessionParts {
    pub torrent: Arc<TorrentMetadata>,
    pub profile: ClientProfile,
    pub identity: ClientIdentity,
    pub settings: SessionSettings,
    pub tracker: Arc<dyn TrackerClient>,
    pub clock: Arc<dyn Clock>,
    pub random: StdRng,
    pub log: Arc<dyn LogSink>,
    pub listeners: PeerListenerRegistry,
}

struct Core {
    identity: ClientIdentity,
    transfer: TransferState,
    random: StdRng,
    state: SessionState,
    elapsed: Duration,
    /// Seconds; may go below zero when a retry is scheduled.
    since_announce: f64,
    since_attempt: f64,
    since_key: f64,
    tracker_min_interval: i32,
    interval: i32,
    seeders: Option<i32>,
    leechers: Option<i32>,
    last_error: Option<String>,
    /// Trackers that accepted our "started": after a failover the next tracker gets its own.
    started_on: HashSet<String>,
    /// Counters only grow once a tracker has answered, as a real client has no peers before that.
    counting: bool,
    completed_pending: bool,
    consecutive_refusals: u32,
    consecutive_failures: u32,
    stop_condition_met: bool,
    tracker_index: usize,
    /// BEP 3: the "tracker id" each tracker gave, sent back to it.
    tracker_ids: HashMap<String, Vec<u8>>,
}

pub struct RatioSession {
    torrent: Arc<TorrentMetadata>,
    profile: ClientProfile,
    settings: SessionSettings,
    tracker: Arc<dyn TrackerClient>,
    clock: Arc<dyn Clock>,
    log: Arc<dyn LogSink>,
    listeners: PeerListenerRegistry,
    port: u16,
    core: Mutex<Core>,
    announce_requested: AtomicBool,
    started: AtomicBool,
    cancel: CancellationToken,
    snapshot: watch::Sender<SessionSnapshot>,
    done: watch::Sender<bool>,
    subscribers: Mutex<Vec<SnapshotCallback>>,
}

enum Outcome {
    Continue,
    Faulted,
    Cancelled,
}

impl RatioSession {
    #[must_use]
    pub fn new(parts: SessionParts) -> Arc<Self> {
        let SessionParts {
            torrent,
            profile,
            identity,
            mut settings,
            tracker,
            clock,
            mut random,
            log,
            listeners,
        } = parts;
        if !(1..=65535).contains(&settings.port) {
            settings.port = 0;
        }
        if settings.local_ip.parse::<IpAddr>().is_err() {
            settings.local_ip = "127.0.0.1".into();
        }
        let port = u16::try_from(settings.port)
            .ok()
            .filter(|&p| p > 0)
            .unwrap_or_else(|| ports::pick(&profile.port_ranges, &mut random));
        let mut transfer = TransferState::new(
            torrent.total_length,
            settings.initial_percent_complete,
            settings.upload_rate,
            settings.download_rate,
            torrent.piece_length,
        );
        transfer.upload_jitter = settings.upload_jitter;
        transfer.download_jitter = settings.download_jitter;
        let core = Core {
            identity,
            transfer,
            random,
            state: SessionState::Idle,
            elapsed: Duration::ZERO,
            since_announce: 0.0,
            since_attempt: 0.0,
            since_key: 0.0,
            tracker_min_interval: 0,
            interval: settings.interval.clamp(MIN_INTERVAL, MAX_INTERVAL),
            seeders: None,
            leechers: None,
            last_error: None,
            started_on: HashSet::new(),
            counting: false,
            completed_pending: false,
            consecutive_refusals: 0,
            consecutive_failures: 0,
            stop_condition_met: false,
            tracker_index: 0,
            tracker_ids: HashMap::new(),
        };
        let first = build_snapshot(&core, &settings, port);
        Arc::new(Self {
            torrent,
            profile,
            settings,
            tracker,
            clock,
            log,
            listeners,
            port,
            core: Mutex::new(core),
            announce_requested: AtomicBool::new(false),
            started: AtomicBool::new(false),
            cancel: CancellationToken::new(),
            snapshot: watch::channel(first).0,
            done: watch::channel(false).0,
            subscribers: Mutex::new(Vec::new()),
        })
    }

    /// Calls `callback` with every new snapshot, on the session task.
    pub fn subscribe(&self, callback: SnapshotCallback) {
        lock(&self.subscribers).push(callback);
    }

    #[must_use]
    pub fn snapshot(&self) -> SessionSnapshot {
        self.snapshot.borrow().clone()
    }

    #[must_use]
    pub fn watch(&self) -> watch::Receiver<SessionSnapshot> {
        self.snapshot.subscribe()
    }

    #[must_use]
    pub fn torrent(&self) -> &TorrentMetadata {
        &self.torrent
    }

    /// Starts the run on the current tokio runtime. A session runs once.
    pub fn start(self: &Arc<Self>) -> Result<(), String> {
        if self.started.swap(true, Ordering::SeqCst) {
            return Err("The session was already started.".into());
        }
        let session = self.clone();
        tokio::spawn(async move { session.run().await });
        Ok(())
    }

    /// Stops the run and waits until the trackers were told; returns at once when it never started.
    pub async fn stop(&self) {
        if !self.started.load(Ordering::SeqCst) {
            return;
        }
        self.cancel.cancel();
        let mut done = self.done.subscribe();
        let _ = done.wait_for(|finished| *finished).await;
    }

    /// How long a manual announce is still refused: at least a minute after the last attempt, and the minimum
    /// interval the tracker asked for, because trackers punish clients that announce too often.
    #[must_use]
    pub fn manual_announce_wait(&self) -> Duration {
        remaining_manual_wait(&lock(&self.core))
    }

    /// Asks for an announce at the next tick. Returns false, and does nothing, when it is too soon.
    pub fn request_announce(&self) -> bool {
        let wait = self.manual_announce_wait();
        if wait > Duration::ZERO {
            self.write(LogLevel::Information, || {
                format!("Announce now ignored: wait {} more", format::duration(wait))
            });
            return false;
        }
        self.announce_requested.store(true, Ordering::SeqCst);
        true
    }

    pub fn set_rates(&self, upload_rate: i64, download_rate: i64) {
        let mut core = lock(&self.core);
        core.transfer.upload_rate = upload_rate.max(0);
        if !core.transfer.is_seeding() {
            core.transfer.download_rate = download_rate.max(0);
        }
    }

    fn write(&self, level: LogLevel, message: impl FnOnce() -> String) {
        if self.log.enabled(level) {
            self.log.log(level, &message());
        }
    }

    async fn run(self: Arc<Self>) {
        self.set_state(SessionState::Starting);
        let mut registration = None;
        let body = AssertUnwindSafe(self.run_body(&mut registration)).catch_unwind().await;
        let announce_stopped = match body {
            Ok(Outcome::Faulted) => {
                self.set_state(SessionState::Faulted);
                false
            }
            Ok(_) => true,
            Err(panic) => {
                let message = panic_message(panic.as_ref());
                lock(&self.core).last_error = Some(message.clone());
                self.write(LogLevel::Error, || {
                    format!("The session stopped because of an unexpected error: {message}")
                });
                self.set_state(SessionState::Faulted);
                false
            }
        };
        if let Some(registration) = registration {
            registration.release().await;
        }
        let any_started = !lock(&self.core).started_on.is_empty();
        if announce_stopped && any_started {
            self.send_stopped().await;
        } else if lock(&self.core).state != SessionState::Faulted {
            self.set_state(SessionState::Stopped);
        }
        self.done.send_replace(true);
    }

    async fn run_body(&self, registration: &mut Option<Registration>) -> Outcome {
        {
            let core = lock(&self.core);
            if !core.transfer.has_pieces() && core.transfer.download_rate <= 0 {
                drop(core);
                self.write(LogLevel::Warning, || {
                    "Nothing will be uploaded: the torrent has no complete piece yet and nothing is downloaded.".into()
                });
            }
        }
        *registration = self.start_listener();
        match self.announce(AnnounceEvent::Started, None).await {
            Outcome::Continue => {}
            other => return other,
        }
        let mut ticker = Ticker::new(self.clock.clone(), TICK);
        let mut last = self.clock.now();
        self.set_state(SessionState::Running);
        loop {
            tokio::select! {
                biased;
                () = self.cancel.cancelled() => return Outcome::Cancelled,
                () = ticker.tick() => {}
            }
            let now = self.clock.now();
            let delta = now.saturating_sub(last);
            last = now;
            let completed = {
                let mut core = lock(&self.core);
                core.elapsed += delta;
                let seconds = delta.as_secs_f64();
                core.since_announce += seconds;
                core.since_attempt += seconds;
                core.since_key += seconds;
                let core = &mut *core;
                let completed = core.counting && core.transfer.advance(delta.min(MAX_CREDITED_STEP), &mut core.random);
                core.completed_pending |= completed;
                completed
            };
            let snapshot = self.publish();
            if self.settings.stop_condition.is_met(&snapshot) {
                let kind = self.settings.stop_condition.kind;
                self.write(LogLevel::Information, || format!("Stop condition reached ({kind})."));
                lock(&self.core).stop_condition_met = true;
                return Outcome::Continue;
            }
            if completed {
                match self.announce(AnnounceEvent::Completed, None).await {
                    Outcome::Continue => {}
                    other => return other,
                }
            }
            let due = {
                let core = lock(&self.core);
                self.announce_requested.load(Ordering::SeqCst) || core.since_announce >= f64::from(core.interval)
            };
            if due {
                self.announce_requested.store(false, Ordering::SeqCst);
                let event = {
                    let mut core = lock(&self.core);
                    self.randomize_rates(&mut core);
                    self.next_event(&core)
                };
                match self.announce(event, None).await {
                    Outcome::Continue => {}
                    other => return other,
                }
            }
        }
    }

    fn start_listener(&self) -> Option<Registration> {
        if !self.settings.listen_for_peers {
            return None;
        }
        let peer_id = percent::decode(&lock(&self.core).identity.peer_id);
        let registration = self.listeners.register(self.port, self.torrent.info_hash, &peer_id);
        let port = self.port;
        if registration.is_some() {
            self.write(LogLevel::Information, || format!("Listening for peers on port {port}."));
        } else {
            self.write(LogLevel::Warning, || {
                format!("Port {port} is already in use, not listening for peers.")
            });
        }
        registration
    }

    /// Every tracker that accepted our "started" hears that we leave, and only those.
    async fn send_stopped(&self) {
        self.set_state(SessionState::Stopping);
        let deadline = tokio::time::Instant::now() + STOP_ANNOUNCE_TIMEOUT;
        let trackers: Vec<TrackerUrl> = {
            let core = lock(&self.core);
            self.torrent
                .trackers
                .iter()
                .filter(|t| core.started_on.contains(t.as_str()))
                .cloned()
                .collect()
        };
        for tracker in trackers {
            let attempt = AssertUnwindSafe(self.announce_with_deadline(tracker, deadline))
                .catch_unwind()
                .await;
            match attempt {
                Ok(true) => {}
                Ok(false) => {
                    self.write(LogLevel::Warning, || "The final 'stopped' announce timed out.".into());
                    break;
                }
                Err(panic) => {
                    let message = panic_message(panic.as_ref());
                    self.write(LogLevel::Warning, || {
                        format!("The final 'stopped' announce failed: {message}")
                    });
                }
            }
        }
        self.set_state(SessionState::Stopped);
    }

    async fn announce_with_deadline(&self, tracker: TrackerUrl, deadline: tokio::time::Instant) -> bool {
        tokio::time::timeout_at(deadline, self.announce_core(AnnounceEvent::Stopped, Some(tracker)))
            .await
            .is_ok()
    }

    /// Returns `Faulted` when the session must end because the tracker refused it.
    async fn announce(&self, event: AnnounceEvent, target: Option<TrackerUrl>) -> Outcome {
        tokio::select! {
            biased;
            () = self.cancel.cancelled() => Outcome::Cancelled,
            outcome = self.announce_core(event, target) => outcome,
        }
    }

    async fn announce_core(&self, event: AnnounceEvent, target: Option<TrackerUrl>) -> Outcome {
        let (url, tracker_url) = {
            let mut core = lock(&self.core);
            core.since_announce = 0.0;
            core.since_attempt = 0.0;
            self.refresh_key_if_due(&mut core, event);
            let tracker_url = target.unwrap_or_else(|| self.current_tracker(&core).clone());
            let tracker_id = core.tracker_ids.get(tracker_url.as_str()).cloned();
            let parameters = AnnounceParameters {
                tracker: &tracker_url,
                info_hash: &self.torrent.info_hash,
                identity: &core.identity,
                port: self.port,
                uploaded: core.transfer.uploaded,
                downloaded: core.transfer.downloaded,
                left: core.transfer.left(),
                total_size: core.transfer.total_size,
                num_want: self.settings.num_want,
                event,
                local_ip: &self.settings.local_ip,
                tracker_id: tracker_id.as_deref(),
            };
            let url = build_announce(&self.profile, &parameters).unwrap_or_else(|message| panic!("{message}"));
            (url, tracker_url)
        };
        let label = event.label();
        self.write(LogLevel::Debug, || format!("Announce URL: {url}"));

        let response = match self.tracker.request(&url, &self.profile).await {
            Ok(reply) => AnnounceResponse::parse(&reply),
            Err(error) => {
                lock(&self.core).last_error = Some(error.0.clone());
                self.write(LogLevel::Warning, || format!("Announce ({label}) failed: {}", error.0));
                if event == AnnounceEvent::Stopped {
                    return Outcome::Continue;
                }
                self.switch_tracker();
                self.schedule_retry(None);
                self.publish();
                return Outcome::Continue;
            }
        };

        if let Some(reason) = response.failure_reason.clone() {
            {
                let mut core = lock(&self.core);
                core.last_error = Some(reason.clone());
                core.consecutive_refusals += 1;
                core.counting |= self.settings.ignore_tracker_failure;
            }
            self.write(LogLevel::Warning, || {
                format!("Announce ({label}) refused by the tracker: {reason}")
            });
            if event == AnnounceEvent::Stopped {
                return Outcome::Continue;
            }
            if response.retry_never && !self.settings.ignore_tracker_failure {
                self.write(LogLevel::Warning, || "The tracker asks not to try again.".into());
                self.publish();
                return Outcome::Faulted;
            }
            let asked = response.retry_in.or_else(|| {
                response
                    .interval
                    .map(|seconds| Duration::from_secs(u64::try_from(seconds.max(0)).unwrap_or(0)))
            });
            self.schedule_retry(asked);
            self.publish();
            let core = lock(&self.core);
            let keep_going = self.settings.ignore_tracker_failure
                || (!core.started_on.is_empty()
                    && event != AnnounceEvent::Started
                    && core.consecutive_refusals < MAX_CONSECUTIVE_REFUSALS);
            return if keep_going {
                Outcome::Continue
            } else {
                Outcome::Faulted
            };
        }

        let needs_scrape = {
            let mut core = lock(&self.core);
            core.last_error = None;
            core.consecutive_refusals = 0;
            core.consecutive_failures = 0;
            core.counting = true;
            if let Some(id) = response.tracker_id.clone() {
                core.tracker_ids.insert(tracker_url.as_str().to_owned(), id);
            }
            if event == AnnounceEvent::Started {
                core.started_on.insert(tracker_url.as_str().to_owned());
            }
            if event == AnnounceEvent::Completed {
                core.completed_pending = false;
            }
            if let Some(interval) = response.interval {
                core.interval = interval.clamp(MIN_INTERVAL, MAX_TRACKER_INTERVAL);
            }
            if let Some(min_interval) = response.min_interval {
                core.tracker_min_interval = min_interval.clamp(0, MAX_TRACKER_INTERVAL);
            }
            response.seeders.is_none() || response.leechers.is_none()
        };
        if let Some(warning) = &response.warning_message {
            self.write(LogLevel::Warning, || format!("Tracker warning: {warning}"));
        }
        if !needs_scrape {
            self.update_swarm(response.seeders, response.leechers);
        } else if event != AnnounceEvent::Stopped && self.settings.request_scrape {
            self.scrape().await;
        }
        self.log_announce(label, event);
        self.publish();
        Outcome::Continue
    }

    fn current_tracker<'a>(&'a self, core: &Core) -> &'a TrackerUrl {
        &self.torrent.trackers[core.tracker_index % self.torrent.trackers.len()]
    }

    /// The event of a regular announce: "started" until the current tracker accepted one, then a "completed" the
    /// tracker has not accepted yet (a lost one is sent again), otherwise none.
    fn next_event(&self, core: &Core) -> AnnounceEvent {
        if !core.started_on.contains(self.current_tracker(core).as_str()) {
            AnnounceEvent::Started
        } else if core.completed_pending {
            AnnounceEvent::Completed
        } else {
            AnnounceEvent::None
        }
    }

    /// Some clients (uTorrent) draw a new key every few minutes; the next announce carries it.
    fn refresh_key_if_due(&self, core: &mut Core, event: AnnounceEvent) {
        let Some(every) = self.settings.key_refresh.filter(|d| !d.is_zero()) else {
            return;
        };
        if event == AnnounceEvent::Stopped || core.since_key < every.as_secs_f64() {
            return;
        }
        let core = &mut *core;
        if let Ok(key) = expand(&self.profile.key_template, &mut core.random, &self.profile.unreserved) {
            core.identity.key = key;
        }
        core.since_key = 0.0;
        let key = core.identity.key.clone();
        self.write(LogLevel::Debug, || format!("New tracker key: {key}"));
    }

    /// When a tracker does not answer, the next attempt goes to the next tracker of the torrent, if it has several.
    fn switch_tracker(&self) {
        let count = self.torrent.trackers.len();
        if count <= 1 {
            return;
        }
        let host = {
            let mut core = lock(&self.core);
            core.tracker_index = (core.tracker_index + 1) % count;
            self.current_tracker(&core).host()
        };
        self.write(LogLevel::Information, || format!("Next attempt goes to {host}"));
    }

    /// After a failure the next announce comes sooner than a full interval, but each new failure in a row doubles
    /// the wait (1, 2, 4... minutes, up to 30), like real clients do. A wait the tracker asked for wins.
    fn schedule_retry(&self, asked: Option<Duration>) {
        let delay = {
            let mut core = lock(&self.core);
            core.consecutive_failures += 1;
            let exponent = i32::try_from((core.consecutive_failures - 1).min(10)).unwrap_or(10);
            let backoff = RETRY_DELAY_SECONDS * 2f64.powi(exponent);
            let delay = match asked.filter(|d| !d.is_zero()) {
                Some(wanted) => wanted.as_secs_f64().min(f64::from(MAX_TRACKER_INTERVAL)),
                None => backoff.min(MAX_RETRY_DELAY_SECONDS),
            };
            core.since_announce = f64::from(core.interval) - delay;
            delay
        };
        self.write(LogLevel::Information, || {
            format!("Next attempt in {}", format::duration(Duration::from_secs_f64(delay)))
        });
    }

    async fn scrape(&self) {
        let url = {
            let core = lock(&self.core);
            build_scrape(&self.profile, self.current_tracker(&core), &self.torrent.info_hash)
        };
        let Some(url) = url else {
            self.write(LogLevel::Information, || {
                "This tracker does not seem to support scrape.".into()
            });
            return;
        };
        let result = self
            .tracker
            .request(&url, &self.profile)
            .await
            .and_then(|reply| ScrapeResponse::parse(&reply, &self.torrent.info_hash));
        match result {
            Ok(scrape) => self.update_swarm(Some(scrape.seeders), Some(scrape.leechers)),
            Err(error) => self.write(LogLevel::Warning, || format!("Scrape failed: {}", error.0)),
        }
    }

    fn update_swarm(&self, seeders: Option<i32>, leechers: Option<i32>) {
        let change = {
            let mut core = lock(&self.core);
            core.seeders = seeders;
            core.leechers = leechers;
            match leechers.filter(|_| self.settings.pause_upload_without_leechers) {
                Some(count) => {
                    // While leeching, the tracker counts us among the leechers.
                    let others = count - i32::from(!core.transfer.is_seeding());
                    let suspend = others <= 0;
                    (suspend != core.transfer.upload_suspended).then(|| {
                        core.transfer.upload_suspended = suspend;
                        suspend
                    })
                }
                None => None,
            }
        };
        match change {
            Some(true) => self.write(LogLevel::Information, || "No leechers: upload paused.".into()),
            Some(false) => self.write(LogLevel::Information, || "Leechers are back: upload resumed.".into()),
            None => {}
        }
    }

    fn randomize_rates(&self, core: &mut Core) {
        if let Some(up) = self.settings.randomize_upload_on_announce {
            core.transfer.upload_rate = up.next_bytes(&mut core.random).max(0);
        }
        if let Some(down) = self.settings.randomize_download_on_announce
            && !core.transfer.is_seeding()
        {
            core.transfer.download_rate = down.next_bytes(&mut core.random).max(0);
        }
    }

    fn log_announce(&self, label: &str, event: AnnounceEvent) {
        let message = {
            let core = lock(&self.core);
            let swarm = match (core.seeders, core.leechers) {
                (Some(seeders), Some(leechers)) => format!(" \u{b7} {seeders} seeders / {leechers} leechers"),
                _ => String::new(),
            };
            let next = if event == AnnounceEvent::Stopped {
                String::new()
            } else {
                format!(" \u{b7} next in {}", format::duration_seconds(i64::from(core.interval)))
            };
            format!(
                "Announce ({label}) ok \u{b7} uploaded {} \u{b7} downloaded {}{swarm}{next}",
                format::byte_size(core.transfer.uploaded),
                format::byte_size(core.transfer.downloaded)
            )
        };
        self.write(LogLevel::Information, || message);
    }

    fn set_state(&self, state: SessionState) {
        lock(&self.core).state = state;
        self.publish();
    }

    fn publish(&self) -> SessionSnapshot {
        let snapshot = build_snapshot(&lock(&self.core), &self.settings, self.port);
        self.snapshot.send_replace(snapshot.clone());
        let subscribers = lock(&self.subscribers);
        for callback in subscribers.iter() {
            if let Err(panic) = std::panic::catch_unwind(AssertUnwindSafe(|| callback(&snapshot))) {
                let message = panic_message(panic.as_ref());
                self.write(LogLevel::Warning, || {
                    format!("A listener of the session failed: {message}")
                });
            }
        }
        snapshot
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn remaining_manual_wait(core: &Core) -> Duration {
    let required = MANUAL_ANNOUNCE_COOLDOWN_SECONDS.max(f64::from(core.tracker_min_interval));
    let remaining = required - core.since_attempt;
    if remaining > 0.0 {
        Duration::from_secs_f64(remaining)
    } else {
        Duration::ZERO
    }
}

fn build_snapshot(core: &Core, settings: &SessionSettings, port: u16) -> SessionSnapshot {
    let until_next = (f64::from(core.interval) - core.since_announce).max(0.0);
    SessionSnapshot {
        state: core.state,
        uploaded: core.transfer.uploaded,
        downloaded: core.transfer.downloaded,
        left: core.transfer.left(),
        total_size: core.transfer.total_size,
        upload_rate: core.transfer.upload_rate,
        download_rate: core.transfer.download_rate,
        actual_upload_rate: core.transfer.current_upload_rate,
        actual_download_rate: core.transfer.current_download_rate,
        seeders: core.seeders,
        leechers: core.leechers,
        interval: core.interval,
        elapsed: core.elapsed,
        until_next_announce: Duration::from_secs_f64(until_next),
        until_manual_announce: remaining_manual_wait(core),
        port,
        last_error: core.last_error.clone(),
        stop_condition_met: core.stop_condition_met,
        prior_uploaded: settings.prior_uploaded.max(0),
        prior_downloaded: settings.prior_downloaded.max(0),
    }
}

fn panic_message(panic: &(dyn std::any::Any + Send)) -> String {
    if let Some(text) = panic.downcast_ref::<&str>() {
        (*text).to_owned()
    } else if let Some(text) = panic.downcast_ref::<String>() {
        text.clone()
    } else {
        "unknown error".into()
    }
}
