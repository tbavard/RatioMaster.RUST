//! What differs between systems: the end of the user session, the accent colour, notifications and words.

use crate::ui::Ui;

pub const IDENTIFIER: &str = "io.github.tbavard.ratiomaster-rust";

#[cfg(windows)]
#[allow(unsafe_code)]
mod windows {
    use std::sync::atomic::{AtomicBool, Ordering};

    use slint::ComponentHandle;
    use slint::winit_030::WinitWindowAccessor;
    use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::System::Registry::{
        HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_DWORD, RegGetValueW, RegSetKeyValueW,
    };
    use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
    use windows_sys::Win32::UI::WindowsAndMessaging::{WM_ENDSESSION, WM_QUERYENDSESSION};

    use crate::ui::Ui;

    static WATCHING: AtomicBool = AtomicBool::new(false);

    /// The window gets no close event at logoff or shutdown, and the process is killed soon after.
    unsafe extern "system" fn subclass(
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        _id: usize,
        _data: usize,
    ) -> LRESULT {
        if message == WM_QUERYENDSESSION || (message == WM_ENDSESSION && wparam != 0) {
            crate::window::persist_now();
        }
        // SAFETY: the message is passed on unchanged to the next procedure of the chain.
        unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
    }

    pub fn watch_session_end(ui: &Ui) {
        if WATCHING.load(Ordering::SeqCst) {
            return;
        }
        let hwnd = ui
            .window
            .window()
            .with_winit_window(|w| match w.window_handle().map(|h| h.as_raw()) {
                Ok(RawWindowHandle::Win32(handle)) => Some(handle.hwnd.get()),
                _ => None,
            });
        let Some(Some(hwnd)) = hwnd else { return };
        // SAFETY: the window lives as long as the application and the procedure has the expected signature.
        unsafe {
            SetWindowSubclass(hwnd as HWND, Some(subclass), 2, 0);
        }
        WATCHING.store(true, Ordering::SeqCst);
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// The accent colour of Windows.
    pub fn accent_color() -> Option<(u8, u8, u8)> {
        let key = wide("Software\\Microsoft\\Windows\\DWM");
        let name = wide("AccentColor");
        let mut value: u32 = 0;
        let mut size = u32::try_from(std::mem::size_of::<u32>()).unwrap_or(4);
        // SAFETY: the strings are NUL-terminated and the output buffer is a u32 whose size is passed.
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                RRF_RT_REG_DWORD,
                std::ptr::null_mut(),
                (&raw mut value).cast(),
                &raw mut size,
            )
        };
        (status == 0).then(|| {
            let [red, green, blue, _] = value.to_le_bytes();
            (red, green, blue)
        })
    }

    /// Notifications of an application without a package need its name and icon in the registry.
    pub fn register_app_id(icon: &std::path::Path) {
        let key = wide(&format!("Software\\Classes\\AppUserModelId\\{}", super::IDENTIFIER));
        for (name, value) in [
            ("DisplayName", "RatioMaster.RUST".to_owned()),
            ("IconUri", icon.display().to_string()),
        ] {
            let name = wide(name);
            let value = wide(&value);
            let bytes = u32::try_from(value.len() * 2).unwrap_or(0);
            // SAFETY: every string is NUL-terminated and `bytes` is the size of `value` in bytes.
            unsafe {
                RegSetKeyValueW(
                    HKEY_CURRENT_USER,
                    key.as_ptr(),
                    name.as_ptr(),
                    REG_SZ,
                    value.as_ptr().cast(),
                    bytes,
                );
            }
        }
    }
}

/// Saves at logoff or shutdown (Windows), or on SIGTERM, SIGHUP and SIGINT, which then exit cleanly.
pub fn watch_session_end(ui: &Ui) {
    #[cfg(windows)]
    windows::watch_session_end(ui);
    #[cfg(not(windows))]
    let _ = ui;
}

pub fn watch_signals(runtime: &tokio::runtime::Handle) {
    #[cfg(unix)]
    runtime.spawn(async move {
        use tokio::signal::unix::{SignalKind, signal};
        let (Ok(mut term), Ok(mut hangup), Ok(mut interrupt)) = (
            signal(SignalKind::terminate()),
            signal(SignalKind::hangup()),
            signal(SignalKind::interrupt()),
        ) else {
            return;
        };
        tokio::select! {
            _ = term.recv() => {}
            _ = hangup.recv() => {}
            _ = interrupt.recv() => {}
        }
        crate::window::persist_now();
        crate::ui::post(|ui| crate::window::request_exit(ui));
    });
    #[cfg(not(unix))]
    let _ = runtime;
}

pub fn accent_color() -> Option<slint::Color> {
    #[cfg(windows)]
    return windows::accent_color().map(|(r, g, b)| slint::Color::from_rgb_u8(r, g, b));
    #[cfg(not(windows))]
    None
}

/// Prepares the notifications; the icon is written next to the data.
pub fn prepare_notifications(data: &std::path::Path) {
    #[cfg(windows)]
    {
        let icon = data.join("notification.png");
        if !icon.is_file() {
            let _ = std::fs::write(&icon, include_bytes!("../icons/128x128.png"));
        }
        windows::register_app_id(&icon);
    }
    #[cfg(not(windows))]
    let _ = data;
}

pub fn notify(title: &str, body: &str) {
    let mut notification = notify_rust::Notification::new();
    notification.summary(title).body(body).appname("RatioMaster.RUST");
    #[cfg(windows)]
    notification.app_id(IDENTIFIER);
    let _ = notification.show();
}

/// The monospaced font of the log.
pub fn mono_font() -> &'static str {
    if cfg!(windows) {
        "Consolas"
    } else if cfg!(target_os = "macos") {
        "Menlo"
    } else {
        "DejaVu Sans Mono"
    }
}

/// Words that differ between systems.
pub struct Wording {
    pub tray: &'static str,
    pub login: &'static str,
    pub firewall: &'static str,
}

pub fn wording() -> Wording {
    if cfg!(windows) {
        Wording {
            tray: "notification area",
            login: "Start RatioMaster.RUST when I sign in to Windows",
            firewall: " (Windows may ask to allow the firewall)",
        }
    } else if cfg!(target_os = "macos") {
        Wording {
            tray: "menu bar",
            login: "Start RatioMaster.RUST when I log in",
            firewall: " (macOS may ask to allow incoming connections)",
        }
    } else {
        Wording {
            tray: "system tray",
            login: "Start RatioMaster.RUST when I log in",
            firewall: "",
        }
    }
}

/// Starts the application at login with --minimized.
pub fn autostart(enable: bool) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let launcher = auto_launch::AutoLaunchBuilder::new()
        .set_app_name("RatioMaster.RUST")
        .set_app_path(&exe.to_string_lossy())
        .set_args(&["--minimized"])
        .build()
        .map_err(|e| e.to_string())?;
    if enable {
        launcher.enable().map_err(|e| e.to_string())
    } else {
        launcher.disable().map_err(|e| e.to_string())
    }
}

pub fn open_path(path: &std::path::Path) -> Result<(), String> {
    if open::that_detached(path).is_ok() {
        return Ok(());
    }
    let fallback = if cfg!(windows) {
        std::process::Command::new("notepad.exe").arg(path).spawn()
    } else if cfg!(target_os = "macos") {
        std::process::Command::new("open").arg("-t").arg(path).spawn()
    } else {
        std::process::Command::new("xdg-open").arg(path).spawn()
    };
    fallback.map(|_| ()).map_err(|e| e.to_string())
}

pub fn open_url(url: &str) -> Result<(), String> {
    open::that_detached(url).map_err(|e| e.to_string())
}
