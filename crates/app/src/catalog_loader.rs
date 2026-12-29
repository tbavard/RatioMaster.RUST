//! The emulated clients: the built-in list, or the user's clients.json when there is one.

use std::path::Path;

use ratiomaster_core::clients::ClientCatalog;
use ratiomaster_core::clients::catalog::EMBEDDED_JSON;

use crate::log::LogStore;

/// Loaded once at start; a user file replaces the built-in catalog entirely.
#[must_use]
pub fn load(path: &Path, log: &LogStore) -> ClientCatalog {
    if !path.exists() {
        return ClientCatalog::load_default();
    }
    match ClientCatalog::load_file(path) {
        Ok(catalog) => {
            log.info(format!("Using the clients defined in {}", path.display()));
            catalog
        }
        Err(error) => {
            log.warn(format!(
                "Ignoring {}, using the built-in clients: {}",
                path.display(),
                error.0
            ));
            ClientCatalog::load_default()
        }
    }
}

/// Writes the built-in catalog as a starting point; an existing file is never replaced.
pub fn ensure_user_file(path: &Path) -> std::io::Result<()> {
    if path.exists() {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, EMBEDDED_JSON)
}
