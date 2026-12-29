//! The torrent list: options, runs, totals and every text the Torrents page shows.

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use ratiomaster_core::clients::ClientCatalog;
use ratiomaster_core::engine::model::ratio_of;
use ratiomaster_core::engine::{RatioSession, SessionSnapshot, SessionState};
use ratiomaster_core::format::{byte_size, duration, fixed, one_optional_decimal};
use ratiomaster_core::torrent::TorrentMetadata;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::library::{LoadedTorrent, TorrentEntry, TorrentLibrary, check_peer_id, to_int};
use crate::log::LogStore;
use crate::memory::{self, MemoryReadResult};
use crate::session_factory::SessionFactory;

const SAVE_DELAY: Duration = Duration::from_millis(500);
const PROGRESS_SAVE_EVERY: Duration = Duration::from_secs(60);
const STOP_ALL_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "TorrentStatus.ts")]
pub enum TorrentStatus {
    Active,
    Retrying,
    Refused,
    Stopped,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "TorrentOptions.ts")]
pub struct TorrentOptions {
    pub client_name: String,
    pub upload_rate_kib: f64,
    pub download_rate_kib: f64,
    pub initial_percent: f64,
    #[ts(type = "number")]
    pub stop_kind_index: i64,
    pub stop_value: f64,
    pub custom_peer_id: String,
    pub custom_key: String,
    pub custom_port: f64,
    pub custom_num_want: f64,
}

/// Everything the page shows for one torrent; computed here so the logic stays testable.
#[derive(Debug, Clone, Serialize, PartialEq, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "TorrentView.ts")]
pub struct TorrentView {
    pub id: String,
    pub name: String,
    pub sub_line: String,
    pub details: String,
    pub details_tooltip: String,
    pub status: TorrentStatus,
    pub not_started: bool,
    pub status_label: String,
    pub status_line: String,
    pub status_tooltip: String,
    pub accessible_name: String,
    pub upload_rate_text: String,
    pub download_rate_text: String,
    pub upload_rate_line: String,
    pub download_rate_line: String,
    pub progress_percent: f64,
    pub progress_line: String,
    pub is_incomplete: bool,
    pub uploaded_text: String,
    pub downloaded_text: String,
    pub ratio_text: String,
    pub swarm_text: String,
    pub elapsed_text: String,
    pub next_announce_text: String,
    pub all_time_text: String,
    pub announce_countdown: String,
    pub announce_label: String,
    pub is_running: bool,
    pub can_start: bool,
    pub can_stop: bool,
    pub can_announce: bool,
    pub has_error: bool,
    pub error_is_refusal: bool,
    pub error_title: String,
    pub error_text: String,
    pub peer_id_problem: String,
    pub identity_status: String,
    pub info_hash: String,
    pub tracker: String,
    pub options: TorrentOptions,
    #[ts(type = "number")]
    pub current_upload_rate: i64,
    #[ts(type = "number")]
    pub current_download_rate: i64,
    #[ts(type = "number")]
    pub session_uploaded: i64,
    #[ts(type = "number")]
    pub all_time_uploaded: i64,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "TorrentTotals.ts")]
pub struct TorrentTotals {
    pub upload_text: String,
    pub download_text: String,
    pub sent_text: String,
    pub all: u32,
    pub active: u32,
    pub errors: u32,
    pub stopped: u32,
}

#[derive(Debug, Clone, Default, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "TorrentsUpdate.ts")]
pub struct TorrentsUpdate {
    pub updated: Vec<TorrentView>,
    pub removed: Vec<String>,
    pub order: Option<Vec<String>>,
    pub totals: TorrentTotals,
}

/// What the application layer is told; the Tauri shell turns it into events and notifications.
pub trait ManagerEvents: Send + Sync {
    fn torrents_changed(&self, update: TorrentsUpdate);
    /// A run ended by itself: refused by the tracker or stopped by its condition.
    fn run_ended(&self, title: &str, body: &str, warning: bool);
}

struct Item {
    torrent: Arc<TorrentMetadata>,
    options: TorrentOptions,
    total_uploaded: i64,
    total_downloaded: i64,
    was_running: bool,
    resume_next_time: bool,
    session: Option<Arc<RatioSession>>,
    last: Option<SessionSnapshot>,
    start_error: Option<String>,
    identity_status: String,
}

impl Item {
    fn new(torrent: Arc<TorrentMetadata>, entry: &TorrentEntry) -> Self {
        Self {
            torrent,
            options: TorrentOptions {
                client_name: entry.client_name.clone(),
                upload_rate_kib: f64::from(entry.upload_rate_ki_b),
                download_rate_kib: f64::from(entry.download_rate_ki_b),
                initial_percent: entry.initial_percent,
                stop_kind_index: entry.stop_kind_index,
                stop_value: entry.stop_value,
                custom_peer_id: entry.custom_peer_id.clone(),
                custom_key: entry.custom_key.clone(),
                custom_port: f64::from(entry.custom_port),
                custom_num_want: f64::from(entry.custom_num_want),
            },
            total_uploaded: entry.total_uploaded,
            total_downloaded: entry.total_downloaded,
            was_running: entry.was_running,
            resume_next_time: false,
            session: None,
            last: None,
            start_error: None,
            identity_status: String::new(),
        }
    }

    fn id(&self) -> String {
        self.torrent.info_hash_hex()
    }

    fn snapshot(&self) -> Option<SessionSnapshot> {
        self.session
            .as_ref()
            .map(|s| s.snapshot())
            .or_else(|| self.last.clone())
    }

    fn is_running(snapshot: Option<&SessionSnapshot>) -> bool {
        matches!(
            snapshot.map(|s| s.state),
            Some(SessionState::Starting | SessionState::Running | SessionState::Stopping)
        )
    }

    fn status(snapshot: Option<&SessionSnapshot>) -> TorrentStatus {
        match snapshot {
            None => TorrentStatus::Stopped,
            Some(s) if matches!(s.state, SessionState::Idle | SessionState::Stopped) => TorrentStatus::Stopped,
            Some(s) if s.state == SessionState::Faulted => TorrentStatus::Refused,
            Some(s) if s.last_error.as_deref().is_some_and(|e| !e.is_empty()) => TorrentStatus::Retrying,
            Some(_) => TorrentStatus::Active,
        }
    }

    fn all_time(&self, snapshot: Option<&SessionSnapshot>) -> (i64, i64) {
        let running = Self::is_running(snapshot);
        let (up, down) = snapshot
            .filter(|_| running)
            .map_or((0, 0), |s| (s.uploaded, s.downloaded));
        (self.total_uploaded + up, self.total_downloaded + down)
    }

    fn entry(&self) -> TorrentEntry {
        let snapshot = self.snapshot();
        let running = Self::is_running(snapshot.as_ref());
        let (total_uploaded, total_downloaded) = self.all_time(snapshot.as_ref());
        let saved_percent = snapshot
            .as_ref()
            .filter(|_| running)
            .and_then(SessionSnapshot::resume_percent)
            .filter(|p| *p > self.options.initial_percent)
            .unwrap_or(self.options.initial_percent);
        TorrentEntry {
            info_hash: self.id(),
            client_name: self.options.client_name.clone(),
            upload_rate_ki_b: to_int(self.options.upload_rate_kib, i32::MAX),
            download_rate_ki_b: to_int(self.options.download_rate_kib, i32::MAX),
            initial_percent: saved_percent,
            stop_kind_index: self.options.stop_kind_index,
            stop_value: self.options.stop_value,
            custom_peer_id: self.options.custom_peer_id.trim().to_owned(),
            custom_key: self.options.custom_key.trim().to_owned(),
            custom_port: to_int(self.options.custom_port, 65535),
            custom_num_want: to_int(self.options.custom_num_want, 1000),
            total_uploaded,
            total_downloaded,
            was_running: running || self.resume_next_time,
        }
        .normalized()
    }

    /// Adds the run to the totals and continues the next run from where this one got.
    fn end_run(&mut self, run: &SessionSnapshot) {
        self.total_uploaded += run.uploaded;
        self.total_downloaded += run.downloaded;
        if let Some(percent) = run.resume_percent().filter(|p| *p > self.options.initial_percent) {
            self.options.initial_percent = percent;
        }
    }

    #[allow(clippy::too_many_lines)]
    fn view(&self, catalog: &ClientCatalog) -> TorrentView {
        let snapshot = self.snapshot();
        let s = snapshot.as_ref();
        let running = Self::is_running(s);
        let status = Self::status(s);
        let torrent = &self.torrent;
        let size = byte_size(torrent.total_length);
        let host = torrent.announce().host();
        let next_announce = match s.filter(|_| running) {
            Some(s) => duration(s.until_next_announce),
            None => "\u{2013}".into(),
        };
        let error_text = s
            .and_then(|s| s.last_error.clone())
            .or_else(|| self.start_error.clone())
            .unwrap_or_default();
        let status_line = match status {
            TorrentStatus::Active => format!("Running \u{b7} next announce in {next_announce}"),
            TorrentStatus::Retrying => format!("Retrying \u{b7} new attempt in {next_announce}"),
            TorrentStatus::Refused => "Refused by the tracker".into(),
            TorrentStatus::Stopped if s.is_none() => "Not started".into(),
            TorrentStatus::Stopped => "Stopped".into(),
        };
        let status_tooltip = match status {
            TorrentStatus::Active => status_line.clone(),
            TorrentStatus::Retrying => format!("Announce failed: {error_text}\nNew attempt in {next_announce}"),
            TorrentStatus::Refused => format!("Refused by the tracker: {error_text}"),
            TorrentStatus::Stopped => "Stopped".into(),
        };
        let status_label = match status {
            TorrentStatus::Retrying => "Retrying",
            TorrentStatus::Refused => "Refused",
            TorrentStatus::Stopped if s.is_some() => "Stopped",
            _ => "",
        };
        let active = status == TorrentStatus::Active;
        let rate = |value: i64, arrow: &str| format!("{arrow} {}/s", byte_size(value));
        let upload_rate_text = s
            .filter(|_| active)
            .map(|s| rate(s.actual_upload_rate, "\u{2191}"))
            .unwrap_or_default();
        let download_rate_text = s
            .filter(|s| active && s.left > 0 && s.download_rate > 0)
            .map(|s| rate(s.actual_download_rate, "\u{2193}"))
            .unwrap_or_default();
        let progress = s.map_or_else(
            || {
                if self.options.initial_percent.is_finite() {
                    self.options.initial_percent.clamp(0.0, 100.0)
                } else {
                    0.0
                }
            },
            SessionSnapshot::percent_complete,
        );
        let (all_up, all_down) = self.all_time(s);
        let all_time_ratio = ratio_of(all_up, all_down, torrent.total_length);
        let all_time_text = format!(
            "All runs: \u{2191} {}  \u{b7}  \u{2193} {}{}",
            byte_size(all_up),
            byte_size(all_down),
            all_time_ratio
                .map(|r| format!("  \u{b7}  ratio {}", fixed(r, 2)))
                .unwrap_or_default()
        );
        let manual_wait = s
            .filter(|s| s.state == SessionState::Running)
            .map(|s| s.until_manual_announce);
        let countdown = manual_wait.filter(|w| !w.is_zero()).map(duration).unwrap_or_default();
        let announce_label = if countdown.is_empty() {
            "Announce now".to_owned()
        } else {
            format!("Announce in {countdown}")
        };
        let error_title = if self.start_error.is_some() && !running {
            "This torrent cannot start"
        } else {
            match s.map(|s| s.state) {
                Some(SessionState::Faulted) => "The tracker refused this torrent",
                Some(SessionState::Running) => "Announce failed",
                _ => "Tracker problem",
            }
        };
        let count = |value: Option<i32>| value.map_or_else(|| "\u{2013}".to_owned(), |v| v.to_string());
        let files = if torrent.files.len() == 1 {
            "1 file".to_owned()
        } else {
            format!("{} files", torrent.files.len())
        };
        let name = torrent.name.clone();
        let accessible = format!(
            "{name}, {}",
            if status_label.is_empty() {
                &status_line
            } else {
                status_label
            }
        );
        TorrentView {
            id: self.id(),
            sub_line: format!(
                "{size}  \u{b7}  {host}  \u{b7}  {}",
                catalog.get_or_default(&self.options.client_name).name
            ),
            details: format!("{size}  \u{b7}  {files}  \u{b7}  {host}"),
            details_tooltip: format!("{}\n{}", torrent.announce().as_str(), torrent.info_hash_hex()),
            status,
            not_started: s.is_none(),
            status_label: status_label.into(),
            status_line,
            status_tooltip,
            accessible_name: accessible,
            upload_rate_text,
            download_rate_text,
            upload_rate_line: s
                .filter(|_| running)
                .map_or_else(|| "\u{2013}".into(), |s| rate(s.actual_upload_rate, "\u{2191}")),
            download_rate_line: s
                .filter(|_| running)
                .map_or_else(|| "\u{2013}".into(), |s| rate(s.actual_download_rate, "\u{2193}")),
            progress_percent: progress,
            progress_line: format!("{} % done", one_optional_decimal(progress)),
            is_incomplete: progress < 100.0,
            uploaded_text: byte_size(s.map_or(0, |s| s.uploaded)),
            downloaded_text: byte_size(s.map_or(0, |s| s.downloaded)),
            ratio_text: s
                .and_then(SessionSnapshot::ratio)
                .map_or_else(|| "\u{2013}".into(), |r| fixed(r, 2)),
            swarm_text: format!(
                "{} / {}",
                count(s.and_then(|s| s.seeders)),
                count(s.and_then(|s| s.leechers))
            ),
            elapsed_text: duration(s.map_or(Duration::ZERO, |s| s.elapsed)),
            next_announce_text: next_announce,
            all_time_text,
            announce_countdown: countdown,
            announce_label,
            is_running: running,
            can_start: !running,
            can_stop: matches!(s.map(|s| s.state), Some(SessionState::Starting | SessionState::Running)),
            can_announce: manual_wait.is_some_and(|w| w.is_zero()),
            has_error: !error_text.is_empty(),
            error_is_refusal: s.is_some_and(|s| s.state == SessionState::Faulted),
            error_title: error_title.into(),
            error_text,
            peer_id_problem: check_peer_id(&self.options.custom_peer_id).unwrap_or_default(),
            identity_status: self.identity_status.clone(),
            info_hash: torrent.info_hash_hex(),
            tracker: torrent.announce().as_str().to_owned(),
            options: self.options.clone(),
            current_upload_rate: s.filter(|_| active).map_or(0, |s| s.actual_upload_rate),
            current_download_rate: s.filter(|_| active).map_or(0, |s| s.actual_download_rate),
            session_uploaded: s.filter(|_| running).map_or(0, |s| s.uploaded),
            all_time_uploaded: all_up,
            name,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "ReorderKind.ts")]
pub enum ReorderKind {
    NameAz,
    NameZa,
    Status,
}

/// What happened to the files given to [`TorrentManager::add_files`].
#[derive(Debug, Clone, Default, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "AddResult.ts")]
pub struct AddResult {
    /// The torrent to select: the last one added or found already in the list.
    pub select_id: Option<String>,
    pub errors: Vec<AddError>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "AddError.ts")]
pub struct AddError {
    pub file: String,
    pub message: String,
}

pub struct Defaults {
    pub client_name: String,
    pub upload_rate_kib: i32,
    pub download_rate_kib: i32,
}

pub struct TorrentManager {
    items: Mutex<Vec<Item>>,
    library: TorrentLibrary,
    factory: SessionFactory,
    catalog: Arc<ClientCatalog>,
    log: LogStore,
    events: Arc<dyn ManagerEvents>,
    published: Mutex<HashMap<String, TorrentView>>,
    published_order: Mutex<Vec<String>>,
    save_generation: AtomicU64,
    last_progress_save: Mutex<Instant>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl TorrentManager {
    pub fn new(
        loaded: Vec<LoadedTorrent>,
        library: TorrentLibrary,
        factory: SessionFactory,
        catalog: Arc<ClientCatalog>,
        log: LogStore,
        events: Arc<dyn ManagerEvents>,
    ) -> Arc<Self> {
        let items = loaded.into_iter().map(|l| Item::new(l.torrent, &l.entry)).collect();
        Arc::new(Self {
            items: Mutex::new(items),
            library,
            factory,
            catalog,
            log,
            events,
            published: Mutex::new(HashMap::new()),
            published_order: Mutex::new(Vec::new()),
            save_generation: AtomicU64::new(0),
            last_progress_save: Mutex::new(Instant::now()),
        })
    }

    #[must_use]
    pub fn views(&self) -> Vec<TorrentView> {
        lock(&self.items).iter().map(|item| item.view(&self.catalog)).collect()
    }

    #[must_use]
    pub fn totals(&self) -> TorrentTotals {
        totals(&self.views())
    }

    #[must_use]
    pub fn entries(&self) -> Vec<TorrentEntry> {
        lock(&self.items).iter().map(Item::entry).collect()
    }

    pub fn save_now(&self) {
        self.save_generation.fetch_add(1, Ordering::SeqCst);
        self.library.save(&self.entries());
    }

    pub fn schedule_save(self: &Arc<Self>) {
        let generation = self.save_generation.fetch_add(1, Ordering::SeqCst) + 1;
        let manager = self.clone();
        tokio::spawn(async move {
            tokio::time::sleep(SAVE_DELAY).await;
            if manager.save_generation.load(Ordering::SeqCst) == generation {
                manager.library.save(&manager.entries());
            }
        });
    }

    /// Starts again the torrents that were running when the application closed.
    pub fn resume_running(self: &Arc<Self>) {
        let ids: Vec<String> = lock(&self.items)
            .iter()
            .filter(|i| i.was_running || i.resume_next_time)
            .map(Item::id)
            .collect();
        for id in &ids {
            self.start(id);
        }
        if !ids.is_empty() {
            self.log.info(format!(
                "Started again {} torrent(s) that were running when RatioMaster.RUST closed.",
                ids.len()
            ));
        }
    }

    pub fn add_files(self: &Arc<Self>, paths: &[impl AsRef<Path>], defaults: &Defaults) -> AddResult {
        let mut result = AddResult::default();
        for path in paths {
            let path = path.as_ref();
            match self.library.import(path) {
                Err(message) => {
                    self.log.error(format!("Could not open {}: {message}", path.display()));
                    let file = path
                        .file_name()
                        .map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned());
                    result.errors.push(AddError { file, message });
                }
                Ok(torrent) => {
                    let id = torrent.info_hash_hex();
                    let mut items = lock(&self.items);
                    if items.iter().any(|i| i.id() == id) {
                        self.log.info(format!("{} is already in the list", torrent.name));
                    } else {
                        let entry = TorrentEntry {
                            info_hash: id.clone(),
                            client_name: defaults.client_name.clone(),
                            upload_rate_ki_b: defaults.upload_rate_kib,
                            download_rate_ki_b: defaults.download_rate_kib,
                            ..TorrentEntry::default()
                        };
                        self.log.info(format!("Added {} ({id})", torrent.name));
                        items.push(Item::new(Arc::new(torrent), &entry));
                    }
                    result.select_id = Some(id);
                }
            }
        }
        self.schedule_save();
        self.publish(true);
        result
    }

    pub fn start(self: &Arc<Self>, id: &str) {
        let mut items = lock(&self.items);
        let Some(item) = items.iter_mut().find(|i| i.id() == id) else {
            return;
        };
        if Item::is_running(item.snapshot().as_ref()) {
            return;
        }
        item.resume_next_time = false;
        item.was_running = false;
        match self.factory.create(&item.torrent, &item.entry()) {
            Err(message) => {
                self.log.error(format!("Cannot start {}: {message}", item.torrent.name));
                item.start_error = Some(message);
            }
            Ok(session) => {
                item.start_error = None;
                item.last = None;
                if let Err(message) = session.start() {
                    item.start_error = Some(message);
                } else {
                    item.session = Some(session);
                }
            }
        }
        drop(items);
        self.publish(false);
    }

    /// Stops a run and waits until its trackers were told.
    pub async fn stop(self: &Arc<Self>, id: &str, resume_next_time: bool) {
        let session = {
            let mut items = lock(&self.items);
            let Some(item) = items.iter_mut().find(|i| i.id() == id) else {
                return;
            };
            item.resume_next_time = resume_next_time && item.session.is_some();
            item.session.clone()
        };
        let Some(session) = session else { return };
        session.stop().await;
        let final_snapshot = session.snapshot();
        {
            let mut items = lock(&self.items);
            if let Some(item) = items.iter_mut().find(|i| i.id() == id)
                && item.session.as_ref().is_some_and(|s| Arc::ptr_eq(s, &session))
            {
                item.session = None;
                item.end_run(&final_snapshot);
                item.last = Some(final_snapshot);
            }
        }
        self.schedule_save();
        self.publish(false);
    }

    pub fn announce(&self, id: &str) {
        if let Some(session) = lock(&self.items)
            .iter()
            .find(|i| i.id() == id)
            .and_then(|i| i.session.clone())
        {
            session.request_announce();
        }
    }

    pub fn start_all(self: &Arc<Self>) {
        let ids: Vec<String> = lock(&self.items)
            .iter()
            .filter(|i| !Item::is_running(i.snapshot().as_ref()))
            .map(Item::id)
            .collect();
        for id in ids {
            self.start(&id);
        }
    }

    pub async fn stop_all(self: &Arc<Self>, resume_next_time: bool) {
        let ids: Vec<String> = lock(&self.items)
            .iter()
            .filter(|i| i.session.is_some())
            .map(Item::id)
            .collect();
        let stops = ids.iter().map(|id| self.stop(id, resume_next_time));
        futures_util::future::join_all(stops).await;
    }

    pub fn announce_all(&self) {
        let ids: Vec<String> = lock(&self.items).iter().map(Item::id).collect();
        for id in ids {
            self.announce(&id);
        }
    }

    pub async fn remove(self: &Arc<Self>, id: &str) {
        self.stop(id, false).await;
        let removed = {
            let mut items = lock(&self.items);
            let index = items.iter().position(|i| i.id() == id);
            index.map(|index| items.remove(index))
        };
        if let Some(item) = removed {
            self.library.delete(&item.id());
            self.log.info(format!("Removed {}", item.torrent.name));
        }
        self.schedule_save();
        self.publish(true);
    }

    pub async fn remove_all(self: &Arc<Self>) {
        self.stop_all(false).await;
        let removed: Vec<Item> = lock(&self.items).drain(..).collect();
        for item in &removed {
            self.library.delete(&item.id());
        }
        self.log.info(format!("Removed {} torrents", removed.len()));
        self.schedule_save();
        self.publish(true);
    }

    /// Changes the options; the speeds apply at once, the rest only while the torrent is stopped.
    pub fn set_options(self: &Arc<Self>, id: &str, options: TorrentOptions) -> Result<(), String> {
        {
            let mut items = lock(&self.items);
            let Some(item) = items.iter_mut().find(|i| i.id() == id) else {
                return Ok(());
            };
            let running = Item::is_running(item.snapshot().as_ref());
            item.options.upload_rate_kib = options.upload_rate_kib;
            item.options.download_rate_kib = options.download_rate_kib;
            if let Some(session) = item.session.as_ref().filter(|_| running)
                && options.upload_rate_kib.is_finite()
                && options.download_rate_kib.is_finite()
            {
                session.set_rates(
                    i64::from(to_int(options.upload_rate_kib, i32::MAX)) * 1024,
                    i64::from(to_int(options.download_rate_kib, i32::MAX)) * 1024,
                );
            }
            if !running {
                let speeds = (item.options.upload_rate_kib, item.options.download_rate_kib);
                item.options = options;
                (item.options.upload_rate_kib, item.options.download_rate_kib) = speeds;
            } else if options != item.options {
                return Err("Stop the torrent to modify these options".into());
            }
        }
        self.schedule_save();
        self.publish(false);
        Ok(())
    }

    pub fn clear_identity(self: &Arc<Self>, id: &str) {
        if let Some(item) = lock(&self.items).iter_mut().find(|i| i.id() == id) {
            item.options.custom_peer_id.clear();
            item.options.custom_key.clear();
            item.options.custom_port = 0.0;
            item.options.custom_num_want = 0.0;
            item.identity_status = "A new identity will be generated at every start.".into();
        }
        self.schedule_save();
        self.publish(false);
    }

    pub async fn read_identity(self: &Arc<Self>, id: &str) {
        let profile = {
            let mut items = lock(&self.items);
            let Some(item) = items.iter_mut().find(|i| i.id() == id) else {
                return;
            };
            let profile = self.catalog.get_or_default(&item.options.client_name).clone();
            item.identity_status = format!("Looking for {}...", profile.name);
            profile
        };
        self.publish(false);
        let result = memory::read(&profile).await;
        let status = result.describe(&profile.name);
        self.log.info(status.clone());
        if let Some(item) = lock(&self.items).iter_mut().find(|i| i.id() == id) {
            item.identity_status = status;
            if let MemoryReadResult::Found(hint) = result {
                item.options.custom_peer_id = hint.peer_id.unwrap_or_default();
                item.options.custom_key = hint.key.unwrap_or_default();
                item.options.custom_port = f64::from(hint.port.unwrap_or(0));
                item.options.custom_num_want = f64::from(hint.num_want.unwrap_or(0));
            }
        }
        self.schedule_save();
        self.publish(false);
    }

    pub fn reorder(self: &Arc<Self>, kind: ReorderKind) {
        {
            let mut items = lock(&self.items);
            let key = |item: &Item| item.torrent.name.to_lowercase();
            match kind {
                ReorderKind::NameAz => items.sort_by_key(key),
                ReorderKind::NameZa => items.sort_by_key(|item| std::cmp::Reverse(key(item))),
                ReorderKind::Status => items.sort_by_key(|item| (Item::status(item.snapshot().as_ref()), key(item))),
            }
        }
        self.schedule_save();
        self.publish(true);
    }

    /// Called every second: notices runs that ended by themselves, saves the progress every minute, publishes.
    pub fn tick(self: &Arc<Self>) {
        let mut ended = Vec::new();
        {
            let mut items = lock(&self.items);
            for item in items.iter_mut() {
                let Some(session) = item.session.clone() else { continue };
                let snapshot = session.snapshot();
                if matches!(snapshot.state, SessionState::Stopped | SessionState::Faulted) {
                    item.session = None;
                    item.end_run(&snapshot);
                    let (all_up, all_down) = item.all_time(None);
                    let ratio = ratio_of(all_up, all_down, item.torrent.total_length);
                    ended.push((item.torrent.name.clone(), snapshot.clone(), all_up, all_down, ratio));
                    item.last = Some(snapshot);
                }
            }
        }
        for (name, snapshot, up, down, ratio) in &ended {
            if snapshot.state == SessionState::Faulted {
                self.events.run_ended(
                    "Torrent refused",
                    &format!("{name}: {}", snapshot.last_error.clone().unwrap_or_default()),
                    true,
                );
            } else if snapshot.stop_condition_met {
                let all_time = format!(
                    "All runs: \u{2191} {}  \u{b7}  \u{2193} {}{}",
                    byte_size(*up),
                    byte_size(*down),
                    ratio
                        .map(|r| format!("  \u{b7}  ratio {}", fixed(r, 2)))
                        .unwrap_or_default()
                );
                self.events.run_ended(
                    "Torrent stopped",
                    &format!("{name} reached its stop condition. {all_time}"),
                    false,
                );
            }
        }
        if !ended.is_empty() {
            self.schedule_save();
        }
        let any_running = lock(&self.items).iter().any(|i| i.session.is_some());
        let mut last = lock(&self.last_progress_save);
        if any_running && last.elapsed() >= PROGRESS_SAVE_EVERY {
            *last = Instant::now();
            drop(last);
            self.save_now();
        }
        self.publish(false);
    }

    /// Sends the views that changed since the last call; `order_changed` also sends the order of the list.
    pub fn publish(&self, order_changed: bool) {
        let views = self.views();
        let order: Vec<String> = views.iter().map(|v| v.id.clone()).collect();
        let mut published = lock(&self.published);
        let mut published_order = lock(&self.published_order);
        let updated: Vec<TorrentView> = views
            .iter()
            .filter(|v| published.get(&v.id) != Some(*v))
            .cloned()
            .collect();
        let removed: Vec<String> = published.keys().filter(|id| !order.contains(id)).cloned().collect();
        let order_changed = order_changed || *published_order != order;
        if updated.is_empty() && removed.is_empty() && !order_changed {
            return;
        }
        for id in &removed {
            published.remove(id);
        }
        for view in &updated {
            published.insert(view.id.clone(), view.clone());
        }
        published_order.clone_from(&order);
        drop(published);
        drop(published_order);
        self.events.torrents_changed(TorrentsUpdate {
            updated,
            removed,
            order: order_changed.then_some(order),
            totals: totals(&views),
        });
    }

    /// The full state, for a page that just loaded.
    #[must_use]
    pub fn snapshot_update(&self) -> TorrentsUpdate {
        let views = self.views();
        TorrentsUpdate {
            order: Some(views.iter().map(|v| v.id.clone()).collect()),
            totals: totals(&views),
            updated: views,
            removed: Vec::new(),
        }
    }

    /// Stops every torrent for the exit, marking the running ones to start again next time; waits at most 10 s.
    pub async fn shutdown(self: &Arc<Self>) {
        if tokio::time::timeout(STOP_ALL_TIMEOUT, self.stop_all(true))
            .await
            .is_err()
        {
            self.log.warn(format!(
                "Some torrents did not stop within {} seconds.",
                STOP_ALL_TIMEOUT.as_secs()
            ));
        }
        self.save_now();
    }

    #[must_use]
    pub fn name_of(&self, id: &str) -> Option<String> {
        lock(&self.items)
            .iter()
            .find(|i| i.id() == id)
            .map(|i| i.torrent.name.clone())
    }

    #[must_use]
    pub fn running_count(&self) -> usize {
        lock(&self.items).iter().filter(|i| i.session.is_some()).count()
    }

    #[must_use]
    pub fn len(&self) -> usize {
        lock(&self.items).len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[must_use]
pub fn totals(views: &[TorrentView]) -> TorrentTotals {
    let count = |status: TorrentStatus| u32::try_from(views.iter().filter(|v| v.status == status).count()).unwrap_or(0);
    let upload: i64 = views.iter().map(|v| v.current_upload_rate).sum();
    let download: i64 = views.iter().map(|v| v.current_download_rate).sum();
    let session: i64 = views.iter().map(|v| v.session_uploaded).sum();
    let all_time: i64 = views.iter().map(|v| v.all_time_uploaded).sum();
    TorrentTotals {
        upload_text: format!("\u{2191} {}/s", byte_size(upload)),
        download_text: format!("\u{2193} {}/s", byte_size(download)),
        sent_text: format!(
            "Sent this session {}  \u{b7}  all time {}",
            byte_size(session),
            byte_size(all_time)
        ),
        all: u32::try_from(views.len()).unwrap_or(0),
        active: count(TorrentStatus::Active),
        errors: count(TorrentStatus::Retrying) + count(TorrentStatus::Refused),
        stopped: count(TorrentStatus::Stopped),
    }
}
