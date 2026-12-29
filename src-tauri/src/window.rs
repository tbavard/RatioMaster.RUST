//! The main window: showing it, the theme, closing to the tray or quitting cleanly, and the tray itself.

use ratiomaster_app::settings::{AppSettings, Theme};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};
use tauri_plugin_notification::NotificationExt;
use tauri_plugin_window_state::{AppHandleExt, StateFlags, WindowExt};

use crate::state::{AppState, Phase, lock};

pub const MAIN: &str = "main";

pub fn main_window(app: &AppHandle) -> Option<WebviewWindow> {
    app.get_webview_window(MAIN)
}

/// Shows the window, restoring it from the tray or the taskbar without changing its size.
pub fn restore(app: &AppHandle) {
    if let Some(window) = main_window(app) {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

/// First show, once the page has loaded: the saved placement, then hidden or minimized when started at login.
pub fn first_show(app: &AppHandle) {
    let state = app.state::<AppState>();
    {
        let mut ready = lock(&state.ui_ready);
        if *ready {
            return;
        }
        *ready = true;
    }
    let Some(window) = main_window(app) else { return };
    let _ = window.restore_state(StateFlags::all());
    if state.start_minimized {
        let settings = state.settings.get();
        if state.has_tray() && (settings.minimize_to_tray || settings.close_to_tray) {
            return;
        }
        let _ = window.show();
        let _ = window.minimize();
        return;
    }
    let _ = window.show();
    let _ = window.set_focus();
}

pub fn apply_theme(app: &AppHandle, theme: Theme) {
    if let Some(window) = main_window(app) {
        let native = match theme {
            Theme::System => None,
            Theme::Light => Some(tauri::Theme::Light),
            Theme::Dark => Some(tauri::Theme::Dark),
        };
        let _ = window.set_theme(native);
    }
}

/// A desktop notification, unless the window is in front of the user.
pub fn notify(app: &AppHandle, title: &str, body: &str) {
    let state = app.state::<AppState>();
    if !state.settings.get().show_notifications {
        return;
    }
    if let Some(window) = main_window(app) {
        let visible = window.is_visible().unwrap_or(false);
        let focused = window.is_focused().unwrap_or(false);
        let minimized = window.is_minimized().unwrap_or(false);
        if visible && focused && !minimized {
            return;
        }
    }
    let _ = app.notification().builder().title(title).body(body).show();
}

pub fn create_tray(app: &AppHandle) -> Option<tauri::tray::TrayIcon> {
    let open = MenuItem::with_id(app, "open", "Open RatioMaster.RUST", true, None::<&str>).ok()?;
    let exit = MenuItem::with_id(app, "exit", "Exit", true, None::<&str>).ok()?;
    let menu = Menu::with_items(app, &[&open, &exit]).ok()?;
    let icon = app.default_window_icon()?.clone();
    TrayIconBuilder::with_id("main")
        .icon(icon)
        .tooltip("RatioMaster.RUST")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "open" => restore(app),
            "exit" => request_exit(app),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            let open = matches!(
                event,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                } | TrayIconEvent::DoubleClick {
                    button: MouseButton::Left,
                    ..
                }
            );
            if open {
                restore(tray.app_handle());
            }
        })
        .build(app)
        .ok()
}

/// The tray icon is shown while the window can go to it.
pub fn update_tray(app: &AppHandle, settings: &AppSettings) {
    let state = app.state::<AppState>();
    let wanted = settings.minimize_to_tray || settings.close_to_tray;
    if let Some(tray) = lock(&state.tray).as_ref() {
        let _ = tray.set_visible(wanted);
    }
    if !wanted
        && let Some(window) = main_window(app)
        && !window.is_visible().unwrap_or(true)
    {
        restore(app);
    }
}

/// The close button: to the tray when asked, otherwise a clean exit.
pub fn on_close_requested(app: &AppHandle) {
    let state = app.state::<AppState>();
    if state.is_stopping() {
        return;
    }
    if state.settings.get().close_to_tray && state.has_tray() {
        if let Some(window) = main_window(app) {
            let _ = window.hide();
        }
        return;
    }
    request_exit(app);
}

pub fn on_resized(app: &AppHandle) {
    let state = app.state::<AppState>();
    if !state.settings.get().minimize_to_tray || !state.has_tray() {
        return;
    }
    if let Some(window) = main_window(app)
        && window.is_minimized().unwrap_or(false)
    {
        let _ = window.hide();
    }
}

/// Stops every torrent (they start again next time), saves everything, then quits.
pub fn request_exit(app: &AppHandle) {
    let state = app.state::<AppState>();
    {
        let mut phase = lock(&state.phase);
        if *phase == Phase::Stopping {
            return;
        }
        *phase = Phase::Stopping;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let state = app.state::<AppState>();
        prepare_exit(&app, &state).await;
        app.exit(0);
    });
}

pub async fn prepare_exit(app: &AppHandle, state: &AppState) {
    *lock(&state.phase) = Phase::Stopping;
    let _ = app.emit("app:closing", true);
    let _ = app.save_window_state(StateFlags::all());
    state.settings.flush();
    if let Some(tray) = lock(&state.tray).as_ref() {
        let _ = tray.set_visible(false);
    }
    state.manager.shutdown().await;
    state.settings.save();
}

/// The session of the user ends: the process may be killed at any moment, so only save, without waiting.
pub fn persist_now(app: &AppHandle) {
    if let Some(state) = app.try_state::<AppState>() {
        state.settings.flush();
        state.manager.save_now();
    }
}
