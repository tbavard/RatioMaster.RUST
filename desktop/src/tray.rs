//! The icon in the notification area: Open and Exit, and a click opens the window.

use tray_icon::menu::{Menu, MenuEvent, MenuId, MenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::ui;

const ICON: &[u8] = include_bytes!("../icons/32x32.png");

fn icon() -> Option<Icon> {
    let decoder = png::Decoder::new(std::io::Cursor::new(ICON));
    let mut reader = decoder.read_info().ok()?;
    let mut buffer = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buffer).ok()?;
    buffer.truncate(info.buffer_size());
    if info.color_type != png::ColorType::Rgba {
        return None;
    }
    Icon::from_rgba(buffer, info.width, info.height).ok()
}

fn build() -> Option<TrayIcon> {
    let open = MenuItem::with_id("open", "Open RatioMaster.RUST", true, None);
    let exit = MenuItem::with_id("exit", "Exit", true, None);
    let menu = Menu::with_items(&[&open, &exit]).ok()?;
    TrayIconBuilder::new()
        .with_icon(icon()?)
        .with_tooltip("RatioMaster.RUST")
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .build()
        .ok()
}

fn listen() {
    MenuEvent::set_event_handler(Some(std::sync::Arc::new(|event: MenuEvent| {
        if event.id == MenuId::new("open") {
            ui::post(crate::app::show);
        } else if event.id == MenuId::new("exit") {
            ui::post(|ui| crate::window::request_exit(ui));
        }
    })));
    TrayIconEvent::set_event_handler(Some(|event: TrayIconEvent| {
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
            ui::post(crate::app::show);
        }
    }));
}

#[cfg(not(target_os = "linux"))]
mod imp {
    use std::cell::RefCell;

    use tray_icon::TrayIcon;

    thread_local! {
        static TRAY: RefCell<Option<TrayIcon>> = const { RefCell::new(None) };
    }

    /// Creates the hidden icon on the interface thread; false when the system has no tray.
    pub fn create() -> bool {
        super::listen();
        let Some(tray) = super::build() else { return false };
        let _ = tray.set_visible(false);
        TRAY.with(|t| *t.borrow_mut() = Some(tray));
        true
    }

    pub fn set_visible(visible: bool) {
        crate::ui::post(move |_| {
            TRAY.with(|t| {
                if let Some(tray) = t.borrow().as_ref() {
                    let _ = tray.set_visible(visible);
                }
            });
        });
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use std::cell::RefCell;
    use std::sync::mpsc;
    use std::time::Duration;

    use gtk::glib;
    use tray_icon::TrayIcon;

    thread_local! {
        static TRAY: RefCell<Option<TrayIcon>> = const { RefCell::new(None) };
    }

    /// The icon needs GTK and its own loop, so it lives on a thread of its own; false without AppIndicator.
    pub fn create() -> bool {
        super::listen();
        let (sender, receiver) = mpsc::channel();
        let started = std::thread::Builder::new().name("tray".into()).spawn(move || {
            if gtk::init().is_err() {
                let _ = sender.send(false);
                return;
            }
            let Some(tray) = super::build() else {
                let _ = sender.send(false);
                return;
            };
            let _ = tray.set_visible(false);
            TRAY.with(|t| *t.borrow_mut() = Some(tray));
            let _ = sender.send(true);
            gtk::main();
        });
        started.is_ok() && receiver.recv_timeout(Duration::from_secs(3)).unwrap_or(false)
    }

    pub fn set_visible(visible: bool) {
        glib::MainContext::default().invoke(move || {
            TRAY.with(|t| {
                if let Some(tray) = t.borrow().as_ref() {
                    let _ = tray.set_visible(visible);
                }
            });
        });
    }
}

pub use imp::{create, set_visible};
