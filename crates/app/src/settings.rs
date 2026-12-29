//! The user settings, stored in settings.json with the field names of RatioMaster.NET.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ratiomaster_core::clients::DEFAULT_CLIENT_NAME;
use ratiomaster_core::net::{ProxySettings, ProxyType};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::files;
use crate::log::LogStore;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "Theme.ts")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "ProxyKind.ts")]
pub enum ProxyKind {
    #[default]
    None,
    Http,
    Socks4,
    Socks4a,
    Socks5,
}

impl From<ProxyKind> for ProxyType {
    fn from(kind: ProxyKind) -> Self {
        match kind {
            ProxyKind::None => ProxyType::None,
            ProxyKind::Http => ProxyType::Http,
            ProxyKind::Socks4 => ProxyType::Socks4,
            ProxyKind::Socks4a => ProxyType::Socks4a,
            ProxyKind::Socks5 => ProxyType::Socks5,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "PascalCase", default)]
#[ts(export, export_to = "AppSettings.ts")]
pub struct AppSettings {
    pub theme: Theme,
    pub minimize_to_tray: bool,
    pub close_to_tray: bool,
    pub client_name: String,
    /// The listening port of each emulated client, drawn once and kept, as a real client keeps its port.
    #[ts(skip)]
    pub client_ports: BTreeMap<String, i32>,
    pub upload_rate_ki_b: i32,
    pub download_rate_ki_b: i32,
    pub interval_seconds: i32,
    pub upload_jitter_enabled: bool,
    pub upload_jitter_min_ki_b: i32,
    pub upload_jitter_max_ki_b: i32,
    pub download_jitter_enabled: bool,
    pub download_jitter_min_ki_b: i32,
    pub download_jitter_max_ki_b: i32,
    pub announce_upload_random_enabled: bool,
    pub announce_upload_min_ki_b: i32,
    pub announce_upload_max_ki_b: i32,
    pub announce_download_random_enabled: bool,
    pub announce_download_min_ki_b: i32,
    pub announce_download_max_ki_b: i32,
    pub request_scrape: bool,
    pub pause_upload_without_leechers: bool,
    pub ignore_tracker_failure: bool,
    pub accept_invalid_certificates: bool,
    pub listen_for_peers: bool,
    pub check_for_updates: bool,
    /// The torrents running when RatioMaster closed start again at the next launch.
    pub resume_torrents_on_start: bool,
    pub start_at_login: bool,
    /// The name of the field in RatioMaster.NET; read once into `start_at_login`.
    #[serde(rename = "StartWithWindows", skip_serializing)]
    #[ts(skip)]
    pub legacy_start_with_windows: Option<bool>,
    pub show_notifications: bool,
    pub include_pre_releases: bool,
    pub skipped_update_version: String,
    pub proxy_type: ProxyKind,
    pub proxy_host: String,
    pub proxy_port: i32,
    pub proxy_user: String,
    /// Only read, from files of RatioMaster.NET or older versions: the password lives in the OS keyring.
    #[serde(rename = "ProxyPassword", skip_serializing)]
    #[ts(skip)]
    pub legacy_proxy_password: Option<String>,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            theme: Theme::System,
            minimize_to_tray: false,
            close_to_tray: false,
            client_name: DEFAULT_CLIENT_NAME.into(),
            client_ports: BTreeMap::new(),
            upload_rate_ki_b: 200,
            download_rate_ki_b: 25,
            interval_seconds: 1800,
            upload_jitter_enabled: true,
            upload_jitter_min_ki_b: 100,
            upload_jitter_max_ki_b: 1000,
            download_jitter_enabled: true,
            download_jitter_min_ki_b: 1,
            download_jitter_max_ki_b: 10,
            announce_upload_random_enabled: false,
            announce_upload_min_ki_b: 100,
            announce_upload_max_ki_b: 1000,
            announce_download_random_enabled: false,
            announce_download_min_ki_b: 10,
            announce_download_max_ki_b: 100,
            request_scrape: true,
            pause_upload_without_leechers: true,
            ignore_tracker_failure: false,
            accept_invalid_certificates: false,
            listen_for_peers: false,
            check_for_updates: true,
            resume_torrents_on_start: true,
            start_at_login: false,
            legacy_start_with_windows: None,
            show_notifications: true,
            include_pre_releases: false,
            skipped_update_version: String::new(),
            proxy_type: ProxyKind::None,
            proxy_host: String::new(),
            proxy_port: 0,
            proxy_user: String::new(),
            legacy_proxy_password: None,
        }
    }
}

impl AppSettings {
    /// Brings every value back into its range, as the settings page does.
    pub fn normalize(&mut self) {
        if let Some(start) = self.legacy_start_with_windows.take() {
            self.start_at_login = start;
        }
        let non_negative = |v: &mut i32| *v = (*v).max(0);
        for value in [
            &mut self.upload_rate_ki_b,
            &mut self.download_rate_ki_b,
            &mut self.upload_jitter_min_ki_b,
            &mut self.upload_jitter_max_ki_b,
            &mut self.download_jitter_min_ki_b,
            &mut self.download_jitter_max_ki_b,
            &mut self.announce_upload_min_ki_b,
            &mut self.announce_upload_max_ki_b,
            &mut self.announce_download_min_ki_b,
            &mut self.announce_download_max_ki_b,
        ] {
            non_negative(value);
        }
        self.interval_seconds = self.interval_seconds.clamp(60, 3600);
        self.proxy_port = self.proxy_port.clamp(0, 65535);
        self.proxy_host = self.proxy_host.trim().to_owned();
    }

    #[must_use]
    pub fn proxy(&self, password: Option<String>) -> ProxySettings {
        ProxySettings {
            kind: self.proxy_type.into(),
            host: self.proxy_host.clone(),
            port: self.proxy_port,
            user_name: Some(self.proxy_user.clone()).filter(|u| !u.is_empty()),
            password,
        }
    }
}

const SAVE_DELAY: Duration = Duration::from_millis(400);

/// The settings in memory and their file; changes are saved after a short pause.
pub struct SettingsStore {
    path: PathBuf,
    current: Mutex<AppSettings>,
    generation: AtomicU64,
    pending: AtomicBool,
    log: LogStore,
}

pub enum Loaded {
    File(AppSettings),
    Missing,
    Unreadable { kept: Option<PathBuf>, message: String },
}

/// Reads settings.json; a file that is not valid JSON is moved aside.
#[must_use]
pub fn read(path: &Path) -> Loaded {
    match std::fs::read_to_string(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Loaded::Missing,
        Err(error) => Loaded::Unreadable {
            kept: None,
            message: files::io_message(&error),
        },
        Ok(text) => match serde_json::from_str::<AppSettings>(&text) {
            Ok(mut settings) => {
                settings.normalize();
                Loaded::File(settings)
            }
            Err(error) => Loaded::Unreadable {
                kept: files::move_aside(path),
                message: error.to_string(),
            },
        },
    }
}

impl SettingsStore {
    #[must_use]
    pub fn new(path: PathBuf, settings: AppSettings, log: LogStore) -> Arc<Self> {
        Arc::new(Self {
            path,
            current: Mutex::new(settings),
            generation: AtomicU64::new(0),
            pending: AtomicBool::new(false),
            log,
        })
    }

    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    #[must_use]
    pub fn get(&self) -> AppSettings {
        lock(&self.current).clone()
    }

    /// Changes the settings in memory; call [`Self::schedule_save`] or [`Self::save`] to write them.
    pub fn update<T>(&self, change: impl FnOnce(&mut AppSettings) -> T) -> T {
        let mut settings = lock(&self.current);
        let result = change(&mut settings);
        settings.normalize();
        result
    }

    pub fn save(&self) -> bool {
        self.pending.store(false, Ordering::SeqCst);
        let settings = self.get();
        let json = serde_json::to_string_pretty(&settings).unwrap_or_default();
        match files::write_atomic(&self.path, json.as_bytes()) {
            Ok(()) => true,
            Err(_) => {
                self.log
                    .warn(format!("Could not save settings to {}", self.path.display()));
                false
            }
        }
    }

    /// Saves after a pause, so typing in a field does not write the file at every key.
    pub fn schedule_save(self: &Arc<Self>) {
        let generation = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        self.pending.store(true, Ordering::SeqCst);
        let store = self.clone();
        tokio::spawn(async move {
            tokio::time::sleep(SAVE_DELAY).await;
            if store.generation.load(Ordering::SeqCst) == generation && store.pending.load(Ordering::SeqCst) {
                store.save();
            }
        });
    }

    /// Saves now when a save is waiting.
    pub fn flush(&self) {
        if self.pending.load(Ordering::SeqCst) {
            self.save();
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
