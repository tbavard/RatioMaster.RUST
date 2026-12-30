//! The state that lives on the interface thread, and the ways to reach it from anywhere.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::Duration;

use ratiomaster_core::clients::ClientCatalog;
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use crate::log_view::LogModel;
use crate::torrents_view::TorrentsModel;
use crate::{ClientFamily, Dialog, MainWindow, Store};

/// The emulated clients by family, in catalog order.
pub struct Families {
    pub list: Vec<(String, Vec<String>)>,
}

impl Families {
    pub fn new(catalog: &ClientCatalog) -> Self {
        let list = catalog
            .families()
            .iter()
            .map(|family| {
                let names = catalog.versions(family).map(|p| p.name.clone()).collect();
                (family.name.clone(), names)
            })
            .collect();
        Self { list }
    }

    pub fn models(catalog: &ClientCatalog) -> (ModelRc<ClientFamily>, ModelRc<SharedString>) {
        let families: Vec<ClientFamily> = catalog
            .families()
            .iter()
            .map(|family| {
                let versions: Vec<SharedString> = catalog
                    .versions(family)
                    .map(|p| SharedString::from(p.display_version()))
                    .collect();
                ClientFamily {
                    name: family.name.as_str().into(),
                    versions: ModelRc::from(Rc::new(VecModel::from(versions))),
                }
            })
            .collect();
        let names: Vec<SharedString> = catalog.families().iter().map(|f| f.name.as_str().into()).collect();
        (
            ModelRc::from(Rc::new(VecModel::from(families))),
            ModelRc::from(Rc::new(VecModel::from(names))),
        )
    }

    /// The profile really used: an unknown name falls back like the catalog does.
    pub fn resolve(&self, client_name: &str) -> (usize, usize) {
        let lower = client_name.to_lowercase();
        for (family, (_, names)) in self.list.iter().enumerate() {
            if let Some(version) = names.iter().position(|n| n.to_lowercase() == lower) {
                return (family, version);
            }
        }
        let prefix = self
            .list
            .iter()
            .enumerate()
            .filter(|(_, (name, _))| lower.starts_with(&format!("{} ", name.to_lowercase())))
            .max_by_key(|(_, (name, _))| name.len());
        if let Some((family, _)) = prefix {
            return (family, 0);
        }
        let fallback = self
            .list
            .iter()
            .position(|(name, _)| name == "qBittorrent")
            .unwrap_or(0);
        (fallback, 0)
    }

    pub fn name(&self, family: i32, version: i32) -> Option<String> {
        let (_, names) = self.list.get(usize::try_from(family).ok()?)?;
        names
            .get(usize::try_from(version).ok()?)
            .or_else(|| names.first())
            .cloned()
    }
}

pub struct DialogRequest {
    pub title: String,
    pub message: String,
    pub confirm: String,
    pub action: Option<Box<dyn FnOnce()>>,
}

pub struct Ui {
    pub window: MainWindow,
    pub families: Families,
    pub torrents: TorrentsModel,
    pub log: LogModel,
    pub dialogs: VecDeque<DialogRequest>,
    pub text_timer: slint::Timer,
    pub password_timer: slint::Timer,
    pub drop_timer: slint::Timer,
    pub dropped: Vec<std::path::PathBuf>,
    pub focused: bool,
    pub hooked: bool,
    pub clipboard: Option<arboard::Clipboard>,
}

thread_local! {
    static UI: RefCell<Option<Ui>> = const { RefCell::new(None) };
}

pub fn install(ui: Ui) {
    UI.with(|cell| *cell.borrow_mut() = Some(ui));
}

pub fn uninstall() -> Option<Ui> {
    UI.with(|cell| cell.borrow_mut().take())
}

/// Runs on the interface thread with the state; None when there is no interface or it is already in use.
pub fn with_ui<R>(f: impl FnOnce(&mut Ui) -> R) -> Option<R> {
    UI.with(|cell| {
        let mut guard = cell.try_borrow_mut().ok()?;
        guard.as_mut().map(f)
    })
}

/// Runs a moment later on the interface thread, outside of the current callback.
pub fn later(f: impl FnOnce(&mut Ui) + 'static) {
    slint::Timer::single_shot(Duration::ZERO, move || {
        with_ui(f);
    });
}

/// Runs on the interface thread, from any thread.
pub fn post(f: impl FnOnce(&mut Ui) + Send + 'static) {
    let _ = slint::invoke_from_event_loop(move || {
        if with_ui_or_retry(f).is_err() {
            // The interface is gone: the application is quitting.
        }
    });
}

fn with_ui_or_retry(f: impl FnOnce(&mut Ui) + 'static) -> Result<(), ()> {
    let mut f = Some(f);
    let done = with_ui(|ui| {
        if let Some(f) = f.take() {
            f(ui);
        }
    });
    if done.is_none()
        && let Some(f) = f
    {
        later(f);
    }
    Ok(())
}

impl Ui {
    pub fn store(&self) -> Store<'_> {
        self.window.global::<Store>()
    }

    fn show_dialog(&self) {
        let dialog = self.dialogs.front().map_or_else(Dialog::default, |d| Dialog {
            open: true,
            title: d.title.as_str().into(),
            message: d.message.as_str().into(),
            confirm_text: d.confirm.as_str().into(),
        });
        self.store().set_dialog(dialog);
    }

    /// Only one dialog shows at a time; the next one waits.
    pub fn push_dialog(&mut self, request: DialogRequest) {
        self.dialogs.push_back(request);
        if self.dialogs.len() == 1 {
            self.show_dialog();
        }
    }

    pub fn error(&mut self, title: &str, message: impl Into<String>) {
        self.push_dialog(DialogRequest {
            title: title.into(),
            message: message.into(),
            confirm: String::new(),
            action: None,
        });
    }

    pub fn confirm(&mut self, title: &str, message: impl Into<String>, confirm: &str, action: impl FnOnce() + 'static) {
        self.push_dialog(DialogRequest {
            title: title.into(),
            message: message.into(),
            confirm: confirm.into(),
            action: Some(Box::new(action)),
        });
    }

    /// Closes the current dialog and gives back its action when it was confirmed.
    pub fn close_dialog(&mut self, confirmed: bool) -> Option<Box<dyn FnOnce()>> {
        let current = self.dialogs.pop_front()?;
        self.show_dialog();
        if confirmed { current.action } else { None }
    }

    pub fn copy_text(&mut self, text: String) {
        if self.clipboard.is_none() {
            self.clipboard = arboard::Clipboard::new().ok();
        }
        let result = match self.clipboard.as_mut() {
            Some(clipboard) => clipboard.set_text(text).map_err(|e| e.to_string()),
            None => Err("The clipboard is not available.".into()),
        };
        if let Err(message) = result {
            self.error("Cannot copy", message);
        }
    }
}

/// Shows an error from any thread.
pub fn error(title: &'static str, message: String) {
    post(move |ui| ui.error(title, message));
}
