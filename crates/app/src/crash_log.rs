//! crash.log: what made the application or a part of it fail. Writing it never fails.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

const MAX_BYTES: u64 = 512 * 1024;

static PATH: OnceLock<PathBuf> = OnceLock::new();

/// Sets the file and writes every panic of the process to it.
pub fn install(path: PathBuf) {
    let _ = PATH.set(path);
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let location = info
            .location()
            .map(|l| format!(" at {}:{}", l.file(), l.line()))
            .unwrap_or_default();
        let message = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| (*s).to_owned())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "panic".into());
        write("panic", &format!("{message}{location}"));
        previous(info);
    }));
}

pub fn write(source: &str, text: &str) {
    if let Some(path) = PATH.get() {
        write_to(path, source, text);
    }
}

pub fn write_to(path: &Path, source: &str, text: &str) {
    if std::fs::metadata(path).is_ok_and(|m| m.len() > MAX_BYTES) {
        let _ = std::fs::remove_file(path);
    }
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = write!(
            file,
            "{} [{source}] {text}\n\n",
            chrono::Local::now().format("%Y-%m-%d %H:%M:%S")
        );
    }
}
