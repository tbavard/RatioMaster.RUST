//! The services of the running application, shared by the interface, the tray and the background tasks.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use ratiomaster_app::log::LogStore;
use ratiomaster_app::secrets::SecretStore;
use ratiomaster_app::settings::SettingsStore;
use ratiomaster_app::torrents::{Defaults, TorrentManager};
use ratiomaster_core::clients::ClientCatalog;

use crate::updates::UpdateController;

pub struct AppState {
    pub log: LogStore,
    pub settings: Arc<SettingsStore>,
    pub secret: Arc<dyn SecretStore>,
    pub catalog: Arc<ClientCatalog>,
    pub manager: Arc<TorrentManager>,
    pub updates: Arc<UpdateController>,
    pub data_dir: PathBuf,
    pub clients_file: PathBuf,
    pub runtime: tokio::runtime::Handle,
    pub start_minimized: bool,
    stopping: AtomicBool,
    restart: AtomicBool,
    tray: AtomicBool,
}

static STATE: OnceLock<Arc<AppState>> = OnceLock::new();

pub struct Services {
    pub log: LogStore,
    pub settings: Arc<SettingsStore>,
    pub secret: Arc<dyn SecretStore>,
    pub catalog: Arc<ClientCatalog>,
    pub manager: Arc<TorrentManager>,
    pub updates: Arc<UpdateController>,
    pub data_dir: PathBuf,
    pub clients_file: PathBuf,
    pub runtime: tokio::runtime::Handle,
    pub start_minimized: bool,
}

pub fn install(services: Services) -> &'static Arc<AppState> {
    let state = Arc::new(AppState {
        log: services.log,
        settings: services.settings,
        secret: services.secret,
        catalog: services.catalog,
        manager: services.manager,
        updates: services.updates,
        data_dir: services.data_dir,
        clients_file: services.clients_file,
        runtime: services.runtime,
        start_minimized: services.start_minimized,
        stopping: AtomicBool::new(false),
        restart: AtomicBool::new(false),
        tray: AtomicBool::new(false),
    });
    let _ = STATE.set(state);
    STATE.get().expect("just set")
}

pub fn get() -> Option<&'static Arc<AppState>> {
    STATE.get()
}

impl AppState {
    pub fn is_stopping(&self) -> bool {
        self.stopping.load(Ordering::SeqCst)
    }

    /// Returns false when the application was already stopping.
    pub fn begin_stopping(&self) -> bool {
        !self.stopping.swap(true, Ordering::SeqCst)
    }

    pub fn end_stopping(&self) {
        self.stopping.store(false, Ordering::SeqCst);
    }

    pub fn has_tray(&self) -> bool {
        self.tray.load(Ordering::SeqCst)
    }

    pub fn set_tray(&self, available: bool) {
        self.tray.store(available, Ordering::SeqCst);
    }

    pub fn request_restart(&self) {
        self.restart.store(true, Ordering::SeqCst);
    }

    pub fn wants_restart(&self) -> bool {
        self.restart.load(Ordering::SeqCst)
    }

    pub fn defaults(&self) -> Defaults {
        let settings = self.settings.get();
        Defaults {
            client_name: settings.client_name,
            upload_rate_kib: settings.upload_rate_ki_b,
            download_rate_kib: settings.download_rate_ki_b,
        }
    }
}

pub fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
