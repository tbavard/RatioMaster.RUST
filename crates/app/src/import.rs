//! One-time import, at the first start, of the data of RatioMaster.NET 2.x or of the older Windows Forms version.
//! The source files are only read.

use std::path::{Path, PathBuf};

use ratiomaster_core::clients::DEFAULT_CLIENT_NAME;
use serde_json::Value;

use crate::library::TorrentEntry;
use crate::settings::{AppSettings, ProxyKind};

pub struct Imported {
    pub settings: AppSettings,
    pub proxy_password: String,
    pub torrents: usize,
    pub source: &'static str,
}

/// %AppData%\RatioMaster (2.x) and %AppData%\RatioMaster.NET (Windows Forms); only Windows had them.
#[must_use]
pub fn legacy_roots() -> Option<(PathBuf, PathBuf)> {
    let app_data = PathBuf::from(std::env::var_os("APPDATA")?);
    Some((app_data.join("RatioMaster"), app_data.join("RatioMaster.NET")))
}

/// Imports from the first source that has settings; torrents and clients.json are copied into `target_root`.
pub fn import_first_found(dotnet2_root: &Path, winforms_root: &Path, target_root: &Path) -> Option<Imported> {
    import_dotnet2(dotnet2_root, target_root).or_else(|| import_winforms(&winforms_root.join("settings.json")))
}

pub fn import_dotnet2(source_root: &Path, target_root: &Path) -> Option<Imported> {
    let text = std::fs::read_to_string(source_root.join("settings.json")).ok()?;
    let mut settings: AppSettings = serde_json::from_str(&text).ok()?;
    settings.normalize();
    let proxy_password = settings
        .legacy_proxy_password
        .take()
        .map(|p| unprotect(&p))
        .unwrap_or_default();
    let mut torrents = 0;
    if let Ok(index) = std::fs::read_to_string(source_root.join("torrents.json"))
        && let Ok(mut entries) = serde_json::from_str::<Vec<TorrentEntry>>(&index)
    {
        let files = target_root.join("torrents");
        let _ = std::fs::create_dir_all(&files);
        entries.retain(|entry| {
            let name = format!("{}.torrent", entry.info_hash);
            std::fs::copy(source_root.join("torrents").join(&name), files.join(&name)).is_ok()
        });
        // Both applications must never announce the same torrent at once.
        for entry in &mut entries {
            entry.was_running = false;
        }
        torrents = entries.len();
        if let Ok(json) = serde_json::to_string_pretty(&entries) {
            let _ = crate::files::write_atomic(&target_root.join("torrents.json"), json.as_bytes());
        }
    }
    let clients = source_root.join("clients.json");
    if clients.exists() {
        let _ = std::fs::copy(&clients, target_root.join("clients.json"));
    }
    Some(Imported {
        settings,
        proxy_password,
        torrents,
        source: "RatioMaster.NET",
    })
}

/// The Windows Forms version stored numbers as strings and never saved "Version" until the user saved once.
#[must_use]
pub fn import_winforms(path: &Path) -> Option<Imported> {
    let text = std::fs::read_to_string(path).ok()?;
    let Value::Object(old) = serde_json::from_str::<Value>(&text).ok()? else {
        return None;
    };
    match old.get("Version").and_then(Value::as_str) {
        None | Some("none") => return None,
        Some(_) => {}
    }
    let number = |key: &str, fallback: i32| -> i32 {
        old.get(key)
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|s| s.parse().ok())
            .unwrap_or(fallback)
    };
    let flag = |key: &str, fallback: bool| old.get(key).and_then(Value::as_bool).unwrap_or(fallback);
    let text_of = |key: &str| old.get(key).and_then(Value::as_str).unwrap_or("").to_owned();
    let defaults = AppSettings::default();
    let client = text_of("Client");
    let client_name = if client.trim().is_empty() {
        DEFAULT_CLIENT_NAME.to_owned()
    } else {
        format!("{} {}", client, text_of("ClientVersion")).trim().to_owned()
    };
    let proxy_type = match text_of("ProxyType").to_uppercase().as_str() {
        "HTTP" => ProxyKind::Http,
        "SOCKS4" => ProxyKind::Socks4,
        "SOCKS4A" => ProxyKind::Socks4a,
        "SOCKS5" => ProxyKind::Socks5,
        _ => ProxyKind::None,
    };
    let mut settings = AppSettings {
        minimize_to_tray: flag("MinimizeToTray", false),
        close_to_tray: flag("CloseToTray", false),
        client_name,
        upload_rate_ki_b: number("UploadRate", defaults.upload_rate_ki_b),
        download_rate_ki_b: number("DownloadRate", defaults.download_rate_ki_b),
        interval_seconds: number("Interval", defaults.interval_seconds),
        upload_jitter_enabled: flag("RandomUpload", true),
        upload_jitter_min_ki_b: number("MinRandUp", 100),
        upload_jitter_max_ki_b: number("MaxRandUp", 1000),
        download_jitter_enabled: flag("RandomDownload", true),
        download_jitter_min_ki_b: number("MinRandDown", 1),
        download_jitter_max_ki_b: number("MaxRandDown", 10),
        announce_upload_random_enabled: flag("RandomUploadNext", false),
        announce_upload_min_ki_b: number("MinRandUpNext", 100),
        announce_upload_max_ki_b: number("MaxRandUpNext", 1000),
        announce_download_random_enabled: flag("RandomDownloadNext", false),
        announce_download_min_ki_b: number("MinRandDownNext", 10),
        announce_download_max_ki_b: number("MaxRandDownNext", 100),
        request_scrape: flag("ScrapeInfo", true),
        ignore_tracker_failure: flag("IgnoreFailureReason", false),
        listen_for_peers: flag("TCPListener", false),
        proxy_type,
        proxy_host: text_of("ProxyHost"),
        proxy_port: number("ProxyPort", 0),
        proxy_user: text_of("ProxyUser"),
        ..defaults
    };
    settings.normalize();
    Some(Imported {
        settings,
        proxy_password: text_of("ProxyPass"),
        torrents: 0,
        source: "the Windows Forms version",
    })
}

/// A password of RatioMaster.NET: plain text, or "dpapi:" + base64 encrypted for the Windows user.
#[must_use]
pub fn unprotect(value: &str) -> String {
    let Some(encoded) = value.strip_prefix("dpapi:") else {
        return value.to_owned();
    };
    use base64::Engine;
    base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .ok()
        .and_then(|bytes| dpapi::unprotect(&bytes))
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .unwrap_or_default()
}

#[cfg(windows)]
#[allow(unsafe_code)]
pub mod dpapi {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{CRYPT_INTEGER_BLOB, CryptProtectData, CryptUnprotectData};

    fn call(data: &[u8], protect: bool) -> Option<Vec<u8>> {
        let input = CRYPT_INTEGER_BLOB {
            cbData: u32::try_from(data.len()).ok()?,
            pbData: data.as_ptr().cast_mut(),
        };
        let mut output = CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: std::ptr::null_mut(),
        };
        // SAFETY: the input blob points to live memory for the call; the output is allocated by Windows and freed
        // with LocalFree after it is copied.
        let ok = unsafe {
            if protect {
                CryptProtectData(
                    &raw const input,
                    std::ptr::null(),
                    std::ptr::null(),
                    std::ptr::null(),
                    std::ptr::null(),
                    0,
                    &raw mut output,
                )
            } else {
                CryptUnprotectData(
                    &raw const input,
                    std::ptr::null_mut(),
                    std::ptr::null(),
                    std::ptr::null(),
                    std::ptr::null(),
                    0,
                    &raw mut output,
                )
            }
        };
        if ok == 0 || output.pbData.is_null() {
            return None;
        }
        // SAFETY: Windows returned a buffer of cbData bytes.
        let bytes = unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize) }.to_vec();
        // SAFETY: the buffer was allocated by Windows for this call.
        unsafe { LocalFree(output.pbData.cast()) };
        Some(bytes)
    }

    #[must_use]
    pub fn unprotect(data: &[u8]) -> Option<Vec<u8>> {
        call(data, false)
    }

    /// Used by tests to build values like RatioMaster.NET wrote them.
    #[must_use]
    pub fn protect(data: &[u8]) -> Option<Vec<u8>> {
        call(data, true)
    }
}

#[cfg(not(windows))]
pub mod dpapi {
    #[must_use]
    pub fn unprotect(_data: &[u8]) -> Option<Vec<u8>> {
        None
    }
}
