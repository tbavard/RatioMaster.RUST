//! What the services tell the page: torrent changes every second, log lines in small batches, notifications.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use ratiomaster_app::log::{LogEntryView, LogStore};
use ratiomaster_app::torrents::{ManagerEvents, TorrentsUpdate};
use tauri::{AppHandle, Emitter};

use crate::state::lock;

pub struct TauriEvents {
    pub app: AppHandle,
}

impl ManagerEvents for TauriEvents {
    fn torrents_changed(&self, update: TorrentsUpdate) {
        let _ = self.app.emit("torrents:changed", update);
    }

    fn run_ended(&self, title: &str, body: &str, _warning: bool) {
        let app = self.app.clone();
        let (title, body) = (title.to_owned(), body.to_owned());
        let _ = self
            .app
            .run_on_main_thread(move || crate::window::notify(&app, &title, &body));
    }
}

/// Sends new log lines about every 150 ms, so a burst arrives in one event.
pub fn stream_log(app: &AppHandle, log: &LogStore) {
    let pending: Arc<Mutex<Vec<LogEntryView>>> = Arc::default();
    let sink = pending.clone();
    log.subscribe(move |entry| lock(&sink).push(entry.view()));
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_millis(150)).await;
            let batch = std::mem::take(&mut *lock(&pending));
            if !batch.is_empty() {
                let _ = app.emit("log:appended", batch);
            }
        }
    });
}
