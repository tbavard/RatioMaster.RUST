//! Small file helpers: atomic replacement and keeping unreadable files aside.

use std::io;
use std::path::{Path, PathBuf};

/// Writes through a ".tmp" file then renames it over the target, so a crash never leaves half a file.
pub fn write_atomic(path: &Path, contents: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut temp = path.as_os_str().to_owned();
    temp.push(".tmp");
    let temp = PathBuf::from(temp);
    std::fs::write(&temp, contents)?;
    std::fs::rename(&temp, path)
}

/// Renames an unreadable file to "<name>.corrupt-yyyyMMddHHmmss" and returns the new path.
#[must_use]
pub fn move_aside(path: &Path) -> Option<PathBuf> {
    let mut target = path.as_os_str().to_owned();
    target.push(format!(".corrupt-{}", chrono::Local::now().format("%Y%m%d%H%M%S")));
    let target = PathBuf::from(target);
    let _ = std::fs::remove_file(&target);
    std::fs::rename(path, &target).ok().map(|()| target)
}

/// The OS message without Rust's " (os error N)" suffix.
#[must_use]
pub fn io_message(error: &io::Error) -> String {
    ratiomaster_core::tracker::http::io_message(error)
}
