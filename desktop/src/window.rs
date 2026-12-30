//! The main window: showing it, its placement, the theme, closing to the tray or quitting cleanly.

use std::path::Path;

use ratiomaster_app::settings::{AppSettings, Theme};
use serde::{Deserialize, Serialize};
use slint::language::ColorScheme;
use slint::winit_030::WinitWindowAccessor;
use slint::{ComponentHandle, PhysicalPosition, PhysicalSize};

use crate::state::{self, AppState};
use crate::ui::{self, Ui};
use crate::{Palette, Store};

const PLACEMENT_FILE: &str = ".window-state.json";

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
struct Placement {
    width: u32,
    height: u32,
    x: i32,
    y: i32,
    #[serde(default)]
    maximized: bool,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct PlacementFile {
    #[serde(default)]
    main: Option<Placement>,
}

fn read_placement(data: &Path) -> Option<Placement> {
    let text = std::fs::read_to_string(data.join(PLACEMENT_FILE)).ok()?;
    let file: PlacementFile = serde_json::from_str(&text).ok()?;
    file.main
        .filter(|p| p.width >= 400 && p.height >= 300 && p.x > -10_000 && p.y > -10_000 && p.x < 20_000 && p.y < 20_000)
}

pub fn save_placement(ui: &Ui, data: &Path) {
    let window = ui.window.window();
    if window.is_minimized() {
        return;
    }
    let size = window.size();
    let position = window.position();
    let placement = Placement {
        width: size.width,
        height: size.height,
        x: position.x,
        y: position.y,
        maximized: window.is_maximized(),
    };
    let file = PlacementFile { main: Some(placement) };
    if let Ok(text) = serde_json::to_string(&file) {
        let _ = std::fs::write(data.join(PLACEMENT_FILE), text);
    }
}

/// First show: the saved placement, then hidden or minimized when started at login.
pub fn first_show(ui: &Ui, state: &AppState) {
    let window = ui.window.window();
    let placement = read_placement(&state.data_dir);
    if let Some(placement) = placement {
        window.set_size(PhysicalSize::new(placement.width, placement.height));
        window.set_position(PhysicalPosition::new(placement.x, placement.y));
        if placement.maximized {
            window.set_maximized(true);
        }
    }
    let center = placement.is_none();
    if state.start_minimized {
        let settings = state.settings.get();
        if state.has_tray() && (settings.minimize_to_tray || settings.close_to_tray) {
            return;
        }
        let _ = ui.window.show();
        window.set_minimized(true);
        return;
    }
    let _ = ui.window.show();
    if center {
        center_on_screen(ui);
    }
    focus(ui);
}

fn center_on_screen(ui: &Ui) {
    ui.window.window().with_winit_window(|w| {
        if let Some(monitor) = w.current_monitor() {
            let (screen, origin, size) = (monitor.size(), monitor.position(), w.outer_size());
            let x = origin.x + (i32::try_from(screen.width).unwrap_or(0) - i32::try_from(size.width).unwrap_or(0)) / 2;
            let y =
                origin.y + (i32::try_from(screen.height).unwrap_or(0) - i32::try_from(size.height).unwrap_or(0)) / 2;
            w.set_outer_position(slint::winit_030::winit::dpi::PhysicalPosition::new(
                x.max(origin.x),
                y.max(origin.y),
            ));
        }
    });
}

fn focus(ui: &Ui) {
    ui.window.window().with_winit_window(|w| w.focus_window());
}

/// Shows the window, restoring it from the tray or the taskbar without changing its size.
pub fn restore(ui: &Ui) {
    let _ = ui.window.show();
    ui.window.window().set_minimized(false);
    focus(ui);
}

fn system_dark(ui: &Ui) -> bool {
    let winit = ui.window.window().with_winit_window(|w| w.theme()).flatten();
    match winit {
        Some(theme) => theme == slint::winit_030::winit::window::Theme::Dark,
        None => {
            let background = ui.window.global::<Palette>().get_background().color();
            u16::from(background.red()) + u16::from(background.green()) + u16::from(background.blue()) < 384
        }
    }
}

pub fn apply_theme(ui: &Ui, theme: Theme) {
    ui.window.global::<Palette>().set_color_scheme(match theme {
        Theme::System => ColorScheme::Unknown,
        Theme::Light => ColorScheme::Light,
        Theme::Dark => ColorScheme::Dark,
    });
    let dark = match theme {
        Theme::System => system_dark(ui),
        Theme::Light => false,
        Theme::Dark => true,
    };
    ui.window.global::<crate::Theme>().set_dark(dark);
    ui.window.window().with_winit_window(|w| {
        w.set_theme(match theme {
            Theme::System => None,
            Theme::Light => Some(slint::winit_030::winit::window::Theme::Light),
            Theme::Dark => Some(slint::winit_030::winit::window::Theme::Dark),
        });
    });
}

/// A desktop notification, unless the window is in front of the user.
pub fn notify(ui: &Ui, title: &str, body: &str) {
    let Some(state) = state::get() else { return };
    if !state.settings.get().show_notifications {
        return;
    }
    let window = ui.window.window();
    if window.is_visible() && ui.focused && !window.is_minimized() {
        return;
    }
    crate::platform::notify(title, body);
}

/// The tray icon is shown while the window can go to it.
pub fn update_tray(ui: &Ui, settings: &AppSettings) {
    let wanted = settings.minimize_to_tray || settings.close_to_tray;
    crate::tray::set_visible(wanted);
    if !wanted && !ui.window.window().is_visible() {
        restore(ui);
    }
}

/// The close button: to the tray when asked, otherwise a clean exit.
pub fn on_close_requested(ui: &Ui) {
    let Some(state) = state::get() else { return };
    if state.is_stopping() {
        return;
    }
    if state.settings.get().close_to_tray && state.has_tray() {
        let _ = ui.window.hide();
        return;
    }
    request_exit(ui);
}

pub fn on_minimized(ui: &Ui) {
    let Some(state) = state::get() else { return };
    if state.settings.get().minimize_to_tray && state.has_tray() {
        let _ = ui.window.hide();
    }
}

/// Stops every torrent (they start again next time), saves everything, then quits.
pub fn request_exit(ui: &Ui) {
    let Some(state) = state::get() else { return };
    if !state.begin_stopping() {
        return;
    }
    save_placement(ui, &state.data_dir);
    state.runtime.spawn(async move {
        prepare_exit(state).await;
        quit();
    });
}

/// Call once the application is stopping (see [`AppState::begin_stopping`]).
pub async fn prepare_exit(state: &AppState) {
    ui::post(|ui| {
        ui.store().set_closing(true);
        save_placement(ui, &state::get().expect("running").data_dir);
    });
    state.settings.flush();
    crate::tray::set_visible(false);
    state.manager.shutdown().await;
    state.settings.save();
}

/// An install that did not start: the application goes on.
pub fn cancel_exit(state: &AppState) {
    state.end_stopping();
    ui::post(|ui| {
        ui.store().set_closing(false);
        if let Some(state) = state::get() {
            update_tray(ui, &state.settings.get());
        }
    });
    state.manager.resume_running();
}

pub fn quit() {
    let _ = slint::invoke_from_event_loop(|| {
        let _ = slint::quit_event_loop();
    });
}

/// The session of the user ends: the process may be killed at any moment, so only save, without waiting.
pub fn persist_now() {
    if let Some(state) = state::get() {
        state.settings.flush();
        state.manager.save_now();
        ui::with_ui(|ui| save_placement(ui, &state.data_dir));
    }
}

pub fn set_dropping(ui: &Ui, dropping: bool) {
    ui.window.global::<Store>().set_dropping(dropping);
}
