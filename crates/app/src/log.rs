//! The log shown on the Log page: the last lines of the application and of every torrent.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use chrono::{DateTime, Local};
use ratiomaster_core::engine::{LogLevel, LogSink};
use serde::Serialize;
use ts_rs::TS;

pub const CAPACITY: usize = 2000;
pub const PALETTE_SIZE: usize = 8;
pub const APPLICATION: &str = "Application";

#[derive(Debug, Clone)]
pub struct LogEntry {
    pub id: u64,
    pub time: DateTime<Local>,
    pub level: LogLevel,
    /// The torrent name, or `None` for the application.
    pub source: Option<String>,
    pub color_index: usize,
    pub message: String,
}

impl LogEntry {
    #[must_use]
    pub fn level_text(&self) -> &'static str {
        level_text(self.level)
    }

    #[must_use]
    pub fn source_label(&self) -> &str {
        self.source.as_deref().unwrap_or(APPLICATION)
    }

    #[must_use]
    pub fn is_problem(&self) -> bool {
        matches!(self.level, LogLevel::Warning | LogLevel::Error)
    }

    /// The text copied to the clipboard or saved to a file.
    #[must_use]
    pub fn line(&self) -> String {
        format!(
            "{} {:<5} [{}] {}",
            self.time.format("%Y-%m-%d %H:%M:%S"),
            self.level_text(),
            self.source_label(),
            self.message
        )
    }

    #[must_use]
    pub fn view(&self) -> LogEntryView {
        LogEntryView {
            id: self.id.to_string(),
            time: self.time.format("%H:%M:%S").to_string(),
            level: self.level_text().into(),
            warning: self.level == LogLevel::Warning,
            error: self.level == LogLevel::Error,
            source: self.source_label().into(),
            is_torrent: self.source.is_some(),
            color_index: u8::try_from(self.color_index).unwrap_or(0),
            message: self.message.clone(),
        }
    }
}

#[must_use]
pub fn level_text(level: LogLevel) -> &'static str {
    match level {
        LogLevel::Debug => "DEBUG",
        LogLevel::Information => "INFO",
        LogLevel::Warning => "WARN",
        LogLevel::Error => "ERROR",
    }
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "LogEntryView.ts")]
pub struct LogEntryView {
    pub id: String,
    pub time: String,
    pub level: String,
    pub warning: bool,
    pub error: bool,
    pub source: String,
    pub is_torrent: bool,
    pub color_index: u8,
    pub message: String,
}

type Listener = Box<dyn Fn(&LogEntry) + Send + Sync>;

#[derive(Default)]
struct State {
    entries: VecDeque<LogEntry>,
    colors: HashMap<String, usize>,
    next_id: u64,
}

/// Keeps the last 2000 lines; Debug lines are dropped, as in the .NET version.
#[derive(Clone, Default)]
pub struct LogStore {
    state: Arc<Mutex<State>>,
    listeners: Arc<Mutex<Vec<Listener>>>,
}

impl LogStore {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Calls `listener` with every new line, on the thread that wrote it.
    pub fn subscribe(&self, listener: impl Fn(&LogEntry) + Send + Sync + 'static) {
        lock(&self.listeners).push(Box::new(listener));
    }

    pub fn app(&self, level: LogLevel, message: impl Into<String>) {
        self.add(level, None, message.into());
    }

    pub fn info(&self, message: impl Into<String>) {
        self.app(LogLevel::Information, message);
    }

    pub fn warn(&self, message: impl Into<String>) {
        self.app(LogLevel::Warning, message);
    }

    pub fn error(&self, message: impl Into<String>) {
        self.app(LogLevel::Error, message);
    }

    /// A sink for the messages of one torrent.
    #[must_use]
    pub fn torrent_sink(&self, name: &str) -> Arc<dyn LogSink> {
        Arc::new(TorrentSink {
            store: self.clone(),
            name: name.to_owned(),
        })
    }

    pub fn add(&self, level: LogLevel, source: Option<String>, message: String) {
        if level < LogLevel::Information {
            return;
        }
        let entry = {
            let mut state = lock(&self.state);
            let color_index = match &source {
                None => 0,
                Some(name) => {
                    let next = state.colors.len() % PALETTE_SIZE;
                    *state.colors.entry(name.clone()).or_insert(next)
                }
            };
            state.next_id += 1;
            let entry = LogEntry {
                id: state.next_id,
                time: Local::now(),
                level,
                source,
                color_index,
                message,
            };
            state.entries.push_back(entry.clone());
            while state.entries.len() > CAPACITY {
                state.entries.pop_front();
            }
            entry
        };
        for listener in lock(&self.listeners).iter() {
            listener(&entry);
        }
    }

    #[must_use]
    pub fn entries(&self) -> Vec<LogEntry> {
        lock(&self.state).entries.iter().cloned().collect()
    }

    #[must_use]
    pub fn lines(&self, ids: &[u64]) -> Vec<String> {
        let state = lock(&self.state);
        ids.iter()
            .filter_map(|id| state.entries.iter().find(|e| e.id == *id))
            .map(LogEntry::line)
            .collect()
    }

    pub fn clear(&self) {
        lock(&self.state).entries.clear();
    }

    #[must_use]
    pub fn color_of(&self, name: &str) -> usize {
        let mut state = lock(&self.state);
        let next = state.colors.len() % PALETTE_SIZE;
        *state.colors.entry(name.to_owned()).or_insert(next)
    }
}

struct TorrentSink {
    store: LogStore,
    name: String,
}

impl LogSink for TorrentSink {
    fn log(&self, level: LogLevel, message: &str) {
        self.store.add(level, Some(self.name.clone()), message.to_owned());
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
