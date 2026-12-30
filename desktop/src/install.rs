//! How this copy was installed, and how it replaces itself with a signed installer of a newer version.

use std::path::PathBuf;

use base64::Engine;
use ratiomaster_core::updates::UpdatePlatform;

/// The minisign key that signs the installers (its private half is a secret of the GitHub repository).
const PUBLIC_KEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IEMxODY2MTNEQzdDNTlDMDIKUldRQ25NWEhQV0dHd1J2MzVWeGdybHVyZUR4SWJjRnlxVTNzVVNVUFkxQXM3YzdIODlQbnlmT2cK";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Format {
    Nsis,
    AppImage(PathBuf),
    Deb,
    App(PathBuf),
}

/// The installer this copy came from, found from where it runs.
pub fn current() -> Option<Format> {
    let exe = std::env::current_exe().ok()?;
    if cfg!(windows) {
        return exe.parent()?.join("uninstall.exe").is_file().then_some(Format::Nsis);
    }
    if cfg!(target_os = "macos") {
        let bundle = exe.parent()?.parent()?.parent()?;
        return (bundle.extension()? == "app").then(|| Format::App(bundle.to_path_buf()));
    }
    if let Some(image) = std::env::var_os("APPIMAGE") {
        return Some(Format::AppImage(PathBuf::from(image)));
    }
    exe.starts_with("/usr").then_some(Format::Deb)
}

pub fn platform() -> UpdatePlatform {
    if cfg!(windows) {
        UpdatePlatform::WindowsNsis
    } else if cfg!(target_os = "macos") {
        UpdatePlatform::MacUniversal
    } else if current() == Some(Format::Deb) {
        UpdatePlatform::LinuxDeb
    } else {
        UpdatePlatform::LinuxAppImage
    }
}

/// Why this copy cannot replace itself; only the link to the release page is offered then.
pub fn blocker() -> Option<&'static str> {
    if cfg!(debug_assertions) {
        return Some("This copy runs from a build folder.");
    }
    let format = current()?;
    if let Format::App(bundle) = &format {
        let path = bundle.to_string_lossy();
        if path.contains("/AppTranslocation/") || path.starts_with("/Volumes/") {
            return Some("Move RatioMaster.RUST to the Applications folder first.");
        }
    }
    None
}

pub fn not_installed() -> bool {
    !cfg!(debug_assertions) && current().is_none()
}

/// Checks the minisign signature published next to the installer.
pub fn verify(data: &[u8], signature: &str) -> Result<(), String> {
    let decode = |text: &str| {
        base64::engine::general_purpose::STANDARD
            .decode(text.trim())
            .ok()
            .and_then(|bytes| String::from_utf8(bytes).ok())
    };
    let key = decode(PUBLIC_KEY).ok_or("The update key is invalid.")?;
    let key = minisign_verify::PublicKey::decode(&key).map_err(|e| e.to_string())?;
    let signature = decode(signature).ok_or("The signature of the update is unreadable.")?;
    let signature = minisign_verify::Signature::decode(&signature).map_err(|e| e.to_string())?;
    key.verify(data, &signature, true)
        .map_err(|_| "The signature of the update does not match: the file was not installed.".to_owned())
}

/// What happens once the new version is in place.
pub enum Installed {
    /// The installer runs on its own and starts the new version (Windows).
    InstallerRuns,
    /// The files are replaced: start the new version.
    Restart,
}

pub fn install(format: &Format, version: &str, data: &[u8]) -> Result<Installed, String> {
    match format {
        Format::Nsis => {
            let path = std::env::temp_dir().join(format!("RatioMaster.RUST_{version}_x64-setup.exe"));
            std::fs::write(&path, data).map_err(|e| e.to_string())?;
            std::process::Command::new(&path)
                .args(["/P", "/R"])
                .spawn()
                .map_err(|e| format!("The installer did not start: {e}"))?;
            Ok(Installed::InstallerRuns)
        }
        Format::Deb => {
            let path = std::env::temp_dir().join(format!("RatioMaster.RUST_{version}_amd64.deb"));
            std::fs::write(&path, data).map_err(|e| e.to_string())?;
            let status = std::process::Command::new("pkexec")
                .args(["dpkg", "-i"])
                .arg(&path)
                .status()
                .map_err(|e| format!("pkexec did not start: {e}"))?;
            let _ = std::fs::remove_file(&path);
            if status.success() {
                Ok(Installed::Restart)
            } else {
                Err("The package was not installed.".into())
            }
        }
        Format::AppImage(image) => {
            replace_file(image, data)?;
            Ok(Installed::Restart)
        }
        Format::App(bundle) => {
            replace_bundle(bundle, data)?;
            Ok(Installed::Restart)
        }
    }
}

fn replace_file(target: &std::path::Path, data: &[u8]) -> Result<(), String> {
    let staged = target.with_extension("new");
    std::fs::write(&staged, data).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(target).map_or(0o755, |m| m.permissions().mode());
        std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(mode)).map_err(|e| e.to_string())?;
    }
    std::fs::rename(&staged, target).map_err(|e| {
        let _ = std::fs::remove_file(&staged);
        e.to_string()
    })
}

#[cfg(target_os = "macos")]
fn replace_bundle(bundle: &std::path::Path, data: &[u8]) -> Result<(), String> {
    let parent = bundle.parent().ok_or("The application folder is unknown.")?;
    let staging = parent.join(".RatioMaster.RUST-update");
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(&staging).map_err(|e| e.to_string())?;
    let archive = flate2::read::GzDecoder::new(data);
    tar::Archive::new(archive).unpack(&staging).map_err(|e| e.to_string())?;
    let new_bundle = std::fs::read_dir(&staging)
        .map_err(|e| e.to_string())?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .find(|path| path.extension().is_some_and(|e| e == "app"))
        .ok_or("The update has no application inside.")?;
    let backup = staging.join("previous.app");
    std::fs::rename(bundle, &backup).map_err(|e| format!("Cannot replace the application: {e}"))?;
    if let Err(error) = std::fs::rename(&new_bundle, bundle) {
        let _ = std::fs::rename(&backup, bundle);
        return Err(format!("Cannot replace the application: {error}"));
    }
    let _ = std::fs::remove_dir_all(&staging);
    Ok(())
}

#[cfg(not(target_os = "macos"))]
fn replace_bundle(_bundle: &std::path::Path, _data: &[u8]) -> Result<(), String> {
    Err("Application bundles exist only on macOS.".into())
}

#[cfg(test)]
mod tests {
    use super::verify;

    const SIGNED: &[u8] = include_bytes!("../testdata/signed.txt");
    const SIGNATURE: &str = include_str!("../testdata/signed.txt.sig");

    #[test]
    fn a_file_signed_with_the_release_key_is_accepted() {
        assert_eq!(verify(SIGNED, SIGNATURE), Ok(()));
    }

    #[test]
    fn a_changed_file_is_refused() {
        let mut changed = SIGNED.to_vec();
        changed[0] ^= 1;
        assert!(verify(&changed, SIGNATURE).is_err());
    }

    #[test]
    fn a_garbled_signature_is_refused() {
        assert!(verify(SIGNED, "not a signature").is_err());
    }
}
