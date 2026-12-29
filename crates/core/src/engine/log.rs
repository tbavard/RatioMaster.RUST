//! Where a session writes its messages.

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
pub enum LogLevel {
    Debug,
    Information,
    Warning,
    Error,
}

pub trait LogSink: Send + Sync {
    fn enabled(&self, level: LogLevel) -> bool {
        level >= LogLevel::Information
    }

    fn log(&self, level: LogLevel, message: &str);
}

/// Drops every message.
pub struct NullLog;

impl LogSink for NullLog {
    fn enabled(&self, _level: LogLevel) -> bool {
        false
    }

    fn log(&self, _level: LogLevel, _message: &str) {}
}
