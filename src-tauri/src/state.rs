//! The services of the running application, shared by commands, events and window handlers.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use ratiomaster_app::log::LogStore;
use ratiomaster_app::secrets::SecretStore;
use ratiomaster_app::settings::SettingsStore;
use ratiomaster_app::torrents::TorrentManager;
use ratiomaster_core::clients::ClientCatalog;
use tauri::tray::TrayIcon;

use crate::updates::UpdateController;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Running,
    Stopping,
}

pub struct Paths {
    pub clients_file: PathBuf,
}

pub struct AppState {
    pub log: LogStore,
    pub settings: Arc<SettingsStore>,
    pub secret: Arc<dyn SecretStore>,
    pub catalog: Arc<ClientCatalog>,
    pub manager: Arc<TorrentManager>,
    pub updates: Arc<UpdateController>,
    pub paths: Paths,
    pub phase: Mutex<Phase>,
    pub tray: Mutex<Option<TrayIcon>>,
    pub start_minimized: bool,
    pub ui_ready: Mutex<bool>,
}

impl AppState {
    pub fn is_stopping(&self) -> bool {
        *lock(&self.phase) == Phase::Stopping
    }

    pub fn has_tray(&self) -> bool {
        lock(&self.tray).is_some()
    }
}

pub fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
