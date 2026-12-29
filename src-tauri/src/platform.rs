//! What differs between systems: the end of the user session and the accent colour.

use tauri::AppHandle;

#[cfg(windows)]
#[allow(unsafe_code)]
mod windows {
    use std::sync::OnceLock;

    use tauri::{AppHandle, Manager};
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
    use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
    use windows_sys::Win32::UI::WindowsAndMessaging::{WM_ENDSESSION, WM_QUERYENDSESSION};

    static APP: OnceLock<AppHandle> = OnceLock::new();

    /// The window gets no close event at logoff or shutdown, and the process is killed soon after.
    unsafe extern "system" fn subclass(
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        _id: usize,
        _data: usize,
    ) -> LRESULT {
        if (message == WM_QUERYENDSESSION || (message == WM_ENDSESSION && wparam != 0))
            && let Some(app) = APP.get()
        {
            crate::window::persist_now(app);
        }
        // SAFETY: the message is passed on unchanged to the next procedure of the chain.
        unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
    }

    pub fn watch_session_end(app: &AppHandle) {
        let _ = APP.set(app.clone());
        let Some(window) = app.get_webview_window(crate::window::MAIN) else {
            return;
        };
        let Ok(hwnd) = window.hwnd() else { return };
        // SAFETY: the window lives as long as the application and the procedure has the expected signature.
        unsafe {
            SetWindowSubclass(hwnd.0, Some(subclass), 2, 0);
        }
    }

    /// The accent colour of Windows, as #RRGGBB.
    pub fn accent_color() -> Option<String> {
        let key: Vec<u16> = "Software\\Microsoft\\Windows\\DWM\0".encode_utf16().collect();
        let name: Vec<u16> = "AccentColor\0".encode_utf16().collect();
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
            format!("#{red:02x}{green:02x}{blue:02x}")
        })
    }
}

pub fn watch_session_end(app: &AppHandle) {
    #[cfg(windows)]
    windows::watch_session_end(app);
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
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
            crate::window::persist_now(&app);
            crate::window::request_exit(&app);
        });
    }
}

pub fn accent_color() -> Option<String> {
    #[cfg(windows)]
    return windows::accent_color();
    #[cfg(not(windows))]
    None
}
