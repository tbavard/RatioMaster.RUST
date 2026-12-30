//! Startup, the callbacks of the interface and the events of the services.

use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ratiomaster_app::catalog_loader;
use ratiomaster_app::import;
use ratiomaster_app::library::TorrentLibrary;
use ratiomaster_app::log::{LogEntryView, LogStore};
use ratiomaster_app::secrets::{KeyringSecret, SecretStore};
use ratiomaster_app::session_factory::SessionFactory;
use ratiomaster_app::settings::{self, AppSettings, Loaded, SettingsStore};
use ratiomaster_app::torrents::{AddResult, ManagerEvents, ReorderKind, TorrentManager, TorrentsUpdate};
use ratiomaster_core::net::peer_listener::PeerListenerRegistry;
use ratiomaster_core::updates::github::is_github_url;
use slint::winit_030::{EventResult, WinitWindowAccessor, winit};
use slint::{ComponentHandle, TimerMode};

use crate::log_view::LogModel;
use crate::platform::{self, IDENTIFIER};
use crate::single_instance::{self, Claim, Launch};
use crate::state::{self, AppState, Services, lock};
use crate::torrents_view::{TorrentsModel, options_of};
use crate::ui::{self, Families, Ui};
use crate::updates::UpdateController;
use crate::{Api, Filter, MainWindow, Page, Store, settings_view, window};

/// The .torrent files given on a command line, resolved against its working folder.
fn torrent_paths(args: &[String], cwd: &Path) -> Vec<PathBuf> {
    args.iter()
        .skip(1)
        .filter(|a| a.to_lowercase().ends_with(".torrent"))
        .map(|a| {
            let path = PathBuf::from(a);
            if path.is_absolute() { path } else { cwd.join(path) }
        })
        .filter(|p| p.is_file())
        .collect()
}

fn load_settings(data: &Path, log: &LogStore, secret: &dyn SecretStore) -> AppSettings {
    let path = data.join("settings.json");
    match settings::read(&path) {
        Loaded::File(mut settings) => {
            if let Some(password) = settings.legacy_proxy_password.take().filter(|p| !p.is_empty()) {
                let _ = secret.set(&import::unprotect(&password));
            }
            settings
        }
        Loaded::Unreadable { kept, .. } => {
            let kept = kept.map_or_else(|| "(not kept)".to_owned(), |p| p.display().to_string());
            log.warn(format!(
                "Could not read settings from {}, using defaults. Unreadable file kept as {kept}",
                path.display()
            ));
            AppSettings::default()
        }
        Loaded::Missing => {
            let imported = import::legacy_roots()
                .and_then(|(dotnet2, winforms)| import::import_first_found(&dotnet2, &winforms, data));
            match imported {
                None => AppSettings::default(),
                Some(imported) => {
                    if !imported.proxy_password.is_empty() {
                        let _ = secret.set(&imported.proxy_password);
                    }
                    log.info(format!(
                        "Imported the settings of {} ({} torrent(s)). Its files were not changed.",
                        imported.source, imported.torrents
                    ));
                    let store = SettingsStore::new(path, imported.settings.clone(), log.clone());
                    store.save();
                    imported.settings
                }
            }
        }
    }
}

fn log_dir(data: &Path) -> PathBuf {
    if std::env::var_os("RATIOMASTER_DATA_DIR").is_some() {
        data.join("logs")
    } else if cfg!(target_os = "macos") {
        dirs::home_dir().map_or_else(|| data.join("logs"), |h| h.join("Library/Logs").join(IDENTIFIER))
    } else {
        dirs::data_local_dir().map_or_else(|| data.join("logs"), |d| d.join(IDENTIFIER).join("logs"))
    }
}

struct SlintEvents;

impl ManagerEvents for SlintEvents {
    fn torrents_changed(&self, update: TorrentsUpdate) {
        ui::post(move |ui| {
            let changed = ui.torrents.apply(update);
            refresh(ui, Some(&changed));
        });
    }

    fn run_ended(&self, title: &str, body: &str, _warning: bool) {
        let (title, body) = (title.to_owned(), body.to_owned());
        ui::post(move |ui| window::notify(ui, &title, &body));
    }
}

fn refresh(ui: &mut Ui, changed: Option<&HashSet<String>>) {
    let store = ui.window.global::<Store>();
    ui.torrents.refresh(&store, &ui.families, changed);
}

fn select_changed(ui: &mut Ui) {
    refresh(ui, Some(&HashSet::new()));
}

fn add_paths(paths: Vec<PathBuf>) {
    if paths.is_empty() {
        return;
    }
    let Some(state) = state::get() else { return };
    let result = state.manager.add_files(&paths, &state.defaults());
    ui::post(move |ui| after_add(ui, result));
}

/// Shows what an add did: selects the torrent, and explains the files that could not be read.
fn after_add(ui: &mut Ui, result: AddResult) {
    if let Some(id) = result.select_id {
        let store = ui.window.global::<Store>();
        if store.get_filter() != Filter::All {
            store.set_filter(Filter::All);
        }
        store.set_search("".into());
        store.set_page(Page::Torrents);
        ui.torrents.select(&id);
        refresh(ui, None);
    }
    for error in result.errors {
        ui.error("Cannot open torrent", format!("{}\n\n{}", error.file, error.message));
    }
}

fn add_dialog(state: &AppState) {
    let dialog = rfd::AsyncFileDialog::new()
        .set_title("Add torrents")
        .add_filter("Torrent files", &["torrent"])
        .pick_files();
    state.runtime.spawn(async move {
        let paths = dialog
            .await
            .map(|files| files.into_iter().map(|f| f.path().to_path_buf()).collect())
            .unwrap_or_default();
        add_paths(paths);
    });
}

fn dropped(ui: &mut Ui) {
    window::set_dropping(ui, false);
    let paths: Vec<PathBuf> = std::mem::take(&mut ui.dropped);
    let files: Vec<PathBuf> = paths
        .into_iter()
        .filter(|p| p.to_string_lossy().to_lowercase().ends_with(".torrent"))
        .collect();
    if files.is_empty() {
        ui.error(
            "No torrent file",
            "Only .torrent files can be added. Folders and other files are ignored.",
        );
        return;
    }
    let Some(state) = state::get() else { return };
    state.runtime.spawn(async move { add_paths(files) });
}

fn joined(lines: &[String]) -> String {
    let newline = if cfg!(windows) { "\r\n" } else { "\n" };
    let mut text = lines.join(newline);
    text.push_str(newline);
    text
}

fn send_draft(ui: &mut Ui) {
    let Some(state) = state::get() else { return };
    let Some(view) = ui.torrents.selected_view() else {
        return;
    };
    let (id, current) = (view.id.clone(), view.options.clone());
    let draft = ui.window.global::<Store>().get_draft();
    let options = options_of(&draft, &ui.families, &current);
    if ui.torrents.sent.as_ref() == Some(&options) {
        return;
    }
    ui.torrents.sent = Some(options.clone());
    if let Err(message) = state.manager.set_options(&id, options) {
        ui.error("Locked while running", message);
    }
}

fn change_settings(ui: &mut Ui, state: &AppState) {
    let before = state.settings.get();
    let shown = ui.window.global::<Store>().get_settings();
    let wanted = settings_view::apply(&shown, &before, &ui.families);
    state.settings.update(|current| {
        let ports = std::mem::take(&mut current.client_ports);
        let skipped = std::mem::take(&mut current.skipped_update_version);
        *current = AppSettings {
            client_ports: ports,
            skipped_update_version: skipped,
            legacy_proxy_password: None,
            legacy_start_with_windows: None,
            ..wanted.clone()
        };
    });
    if wanted.start_at_login != before.start_at_login && platform::autostart(wanted.start_at_login).is_err() {
        state.settings.update(|s| s.start_at_login = before.start_at_login);
        ui.error(
            "Cannot change the start at login",
            "The system did not accept the change.",
        );
    }
    let after = state.settings.get();
    if after.theme != before.theme {
        window::apply_theme(ui, after.theme);
    }
    window::update_tray(ui, &after);
    state.settings.schedule_save();
    let data = settings_view::data_of(&after, &ui.families);
    ui.window.global::<Store>().set_settings(data);
}

fn bind(window: &MainWindow) {
    let api = window.global::<Api>();
    let state = || state::get().expect("the services run");

    api.on_add_torrents(move || add_dialog(state()));
    api.on_select(|id| {
        ui::with_ui(|ui| {
            ui.torrents.select(&id);
            select_changed(ui);
        });
    });
    api.on_move_selection(|delta| {
        ui::with_ui(|ui| {
            ui.torrents.move_selection(delta);
            select_changed(ui);
        });
    });
    api.on_start(move |id| state().manager.start(&id));
    api.on_stop(move |id| {
        let id = id.to_string();
        state()
            .runtime
            .spawn(async move { state().manager.stop(&id, false).await });
    });
    api.on_announce(move |id| state().manager.announce(&id));
    api.on_remove_selected(move || {
        ui::with_ui(|ui| {
            let Some(view) = ui.torrents.selected_view() else {
                return;
            };
            let id = view.id.clone();
            let message = if view.is_running {
                format!(
                    "{} is running. It will be stopped and removed from the list.",
                    view.name
                )
            } else {
                format!("{} will be removed from the list.", view.name)
            };
            ui.confirm("Remove this torrent?", message, "Remove", move || {
                state().runtime.spawn(async move { state().manager.remove(&id).await });
            });
        });
    });
    api.on_start_all(move || state().manager.start_all());
    api.on_stop_all(move || {
        state()
            .runtime
            .spawn(async move { state().manager.stop_all(false).await });
    });
    api.on_announce_all(move || state().manager.announce_all());
    api.on_remove_all(move || {
        ui::with_ui(|ui| {
            let count = ui.torrents.len();
            if count == 0 {
                return;
            }
            let message = format!("The {count} torrents will be stopped and removed from the list.");
            ui.confirm("Remove all torrents?", message, "Remove all", move || {
                state().runtime.spawn(async move { state().manager.remove_all().await });
            });
        });
    });
    api.on_reorder(move |kind| {
        let kind = match kind {
            0 => ReorderKind::NameAz,
            1 => ReorderKind::NameZa,
            _ => ReorderKind::Status,
        };
        state().manager.reorder(kind);
    });
    api.on_copy_field(|field| {
        ui::with_ui(|ui| {
            let Some(view) = ui.torrents.selected_view() else {
                return;
            };
            let text = match field {
                0 => view.name.clone(),
                1 => view.info_hash.clone(),
                _ => view.tracker.clone(),
            };
            ui.copy_text(text);
        });
    });
    api.on_filter_changed(|| {
        ui::with_ui(|ui| refresh(ui, None));
    });
    api.on_draft_changed(|| {
        ui::with_ui(send_draft);
    });
    api.on_draft_text_changed(|| {
        ui::with_ui(|ui| {
            ui.text_timer
                .start(TimerMode::SingleShot, Duration::from_millis(300), || {
                    ui::with_ui(send_draft);
                });
        });
    });
    api.on_read_identity(move || {
        let Some(id) = ui::with_ui(|ui| ui.torrents.selected.clone()).flatten() else {
            return;
        };
        state()
            .runtime
            .spawn(async move { state().manager.read_identity(&id).await });
    });
    api.on_clear_identity(move || {
        if let Some(id) = ui::with_ui(|ui| ui.torrents.selected.clone()).flatten() {
            state().manager.clear_identity(&id);
        }
    });

    api.on_log_filter_changed(|| {
        ui::with_ui(|ui| {
            let store = ui.window.global::<Store>();
            ui.log.rebuild(&store);
        });
    });
    api.on_log_click(|id, toggle, range| {
        ui::with_ui(|ui| ui.log.click(&id, toggle, range));
    });
    api.on_log_copy(move || {
        ui::with_ui(|ui| {
            let text = joined(&state().log.lines(&ui.log.chosen()));
            ui.copy_text(text);
        });
    });
    api.on_log_save(move || {
        let Some(ids) = ui::with_ui(|ui| ui.log.visible_ids()) else {
            return;
        };
        let text = joined(&state().log.lines(&ids));
        let name = format!(
            "RatioMaster.RUST log {}.txt",
            chrono::Local::now().format("%Y-%m-%d %H%M")
        );
        let dialog = rfd::AsyncFileDialog::new()
            .add_filter("Text file", &["txt"])
            .set_file_name(name)
            .save_file();
        state().runtime.spawn(async move {
            if let Some(file) = dialog.await
                && let Err(error) = std::fs::write(file.path(), text)
            {
                ui::error("Cannot save the log", error.to_string());
            }
        });
    });
    api.on_log_clear(move || {
        state().log.clear();
        ui::with_ui(|ui| {
            let store = ui.window.global::<Store>();
            ui.log.clear(&store);
        });
    });

    api.on_settings_changed(move || {
        ui::with_ui(|ui| change_settings(ui, state()));
    });
    api.on_proxy_password_edited(move |password| {
        let password = password.to_string();
        ui::with_ui(|ui| {
            ui.password_timer
                .start(TimerMode::SingleShot, Duration::from_millis(400), move || {
                    let password = password.clone();
                    state().runtime.spawn_blocking(move || {
                        if let Err(message) = state().secret.set(&password) {
                            ui::error("Cannot save the password", message);
                        }
                    });
                });
        });
    });
    api.on_edit_clients_file(move || {
        let path = &state().clients_file;
        let result = catalog_loader::ensure_user_file(path)
            .map_err(|e| e.to_string())
            .and_then(|()| platform::open_path(path));
        if let Err(message) = result {
            ui::with_ui(|ui| ui.error("Cannot open clients.json", message));
        }
    });

    api.on_check_updates(move || {
        state().runtime.spawn(async move { state().updates.check(true).await });
    });
    api.on_install_update(move || {
        state().runtime.spawn(async move { state().updates.install().await });
    });
    api.on_cancel_update(move || state().updates.cancel());
    api.on_skip_update(move || state().updates.skip());
    api.on_dismiss_update(move || state().updates.dismiss());
    api.on_release_notes(move || {
        let Some(page) = state().updates.release_page().filter(|p| is_github_url(p)) else {
            return;
        };
        if let Err(message) = platform::open_url(&page) {
            ui::with_ui(|ui| ui.error("Cannot open the release page", message));
        }
    });
    api.on_project_page(|| {
        if let Err(message) = platform::open_url("https://github.com/tbavard/RatioMaster.RUST") {
            ui::with_ui(|ui| ui.error("Cannot open the page", message));
        }
    });

    api.on_dialog_closed(|confirmed| {
        if let Some(Some(action)) = ui::with_ui(|ui| ui.close_dialog(confirmed)) {
            action();
        }
    });

    window.window().on_close_requested(|| {
        ui::later(|ui| window::on_close_requested(ui));
        slint::CloseRequestResponse::KeepWindowShown
    });
}

/// Listens to the winit window once it exists: minimize, focus, theme and dropped files.
fn hook(ui: &mut Ui) {
    if ui.hooked || !ui.window.window().has_winit_window() {
        return;
    }
    ui.hooked = true;
    platform::watch_session_end(ui);
    if let Some(state) = state::get() {
        window::apply_theme(ui, state.settings.get().theme);
    }
    ui.window.window().on_winit_window_event(|_, event| {
        match event {
            winit::event::WindowEvent::Resized(_) => ui::later(|ui| {
                if ui.window.window().is_minimized() {
                    window::on_minimized(ui);
                }
            }),
            winit::event::WindowEvent::Focused(focused) => {
                let focused = *focused;
                ui::later(move |ui| ui.focused = focused);
            }
            winit::event::WindowEvent::ThemeChanged(_) => ui::later(|ui| {
                if let Some(state) = state::get() {
                    window::apply_theme(ui, state.settings.get().theme);
                }
            }),
            winit::event::WindowEvent::HoveredFile(_) => ui::later(|ui| window::set_dropping(ui, true)),
            winit::event::WindowEvent::HoveredFileCancelled => ui::later(|ui| window::set_dropping(ui, false)),
            winit::event::WindowEvent::DroppedFile(path) => {
                let path = path.clone();
                ui::later(move |ui| {
                    ui.dropped.push(path);
                    ui.drop_timer
                        .start(TimerMode::SingleShot, Duration::from_millis(100), || {
                            ui::with_ui(dropped);
                        });
                });
            }
            _ => {}
        }
        EventResult::Propagate
    });
}

pub fn show(ui: &mut Ui) {
    window::restore(ui);
    hook(ui);
}

fn stream_log(state: &AppState) {
    let pending: Arc<Mutex<Vec<LogEntryView>>> = Arc::default();
    let sink = pending.clone();
    state.log.subscribe(move |entry| lock(&sink).push(entry.view()));
    state.runtime.spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_millis(150)).await;
            let batch = std::mem::take(&mut *lock(&pending));
            if !batch.is_empty() {
                ui::post(move |ui| {
                    let store = ui.window.global::<Store>();
                    ui.log.append(&store, batch);
                });
            }
        }
    });
}

fn fill_store(window: &MainWindow, state: &AppState) {
    let store = window.global::<Store>();
    let words = platform::wording();
    store.set_version(env!("CARGO_PKG_VERSION").into());
    store.set_tray_word(words.tray.into());
    store.set_login_text(words.login.into());
    store.set_firewall_text(words.firewall.into());
    let (families, names) = Families::models(&state.catalog);
    store.set_families(families);
    store.set_family_names(names);
    store.set_memory_read_available(ratiomaster_app::memory::is_available());
    store.set_clients_file(state.clients_file.display().to_string().into());
    store.set_password_in_file(state.secret.uses_file());
    store.set_proxy_password(state.secret.get().into());
    store.set_update(state.updates.view().bar());
    let theme = window.global::<crate::Theme>();
    theme.set_mono_font(platform::mono_font().into());
    if let Some(accent) = platform::accent_color() {
        theme.set_accent(accent);
    }
}

pub fn run() {
    let args: Vec<String> = std::env::args().collect();
    let start_minimized = args.iter().skip(1).any(|a| a.eq_ignore_ascii_case("--minimized"));
    let restarted = args.iter().any(|a| a == "--restarted");
    let cwd = std::env::current_dir().unwrap_or_default();
    let launch = Launch {
        args: args.clone(),
        cwd: cwd.clone(),
    };
    let listener = match single_instance::claim(&launch, restarted) {
        Claim::Forwarded => return,
        Claim::First(listener) => listener,
    };

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("ratiomaster")
        .enable_all()
        .build()
        .expect("the async runtime starts");
    // The callbacks of the interface start sessions and timers: they run inside the runtime.
    let entered = runtime.enter();

    // Another data folder, for tests and benchmarks.
    let data = std::env::var_os("RATIOMASTER_DATA_DIR").map_or_else(
        || dirs::data_dir().unwrap_or_else(std::env::temp_dir).join(IDENTIFIER),
        PathBuf::from,
    );
    let _ = std::fs::create_dir_all(&data);
    ratiomaster_app::crash_log::install(log_dir(&data).join("crash.log"));

    let log = LogStore::new();
    let secret: Arc<dyn SecretStore> = Arc::new(KeyringSecret::new(
        "RatioMaster.RUST",
        "proxy",
        data.join("secrets.json"),
    ));
    let initial = load_settings(&data, &log, secret.as_ref());
    let settings = SettingsStore::new(data.join("settings.json"), initial, log.clone());
    let clients_file = data.join("clients.json");
    let catalog = Arc::new(catalog_loader::load(&clients_file, &log));
    let library = TorrentLibrary::new(data.clone(), log.clone());
    let loaded = library.load_all();
    let factory = SessionFactory {
        settings: settings.clone(),
        catalog: catalog.clone(),
        secret: secret.clone(),
        log: log.clone(),
        listeners: PeerListenerRegistry::new(),
    };
    let manager = TorrentManager::new(
        loaded,
        library,
        factory,
        catalog.clone(),
        log.clone(),
        Arc::new(SlintEvents),
    );
    let updates = UpdateController::new(log.clone(), settings.clone());
    let state = state::install(Services {
        log: log.clone(),
        settings: settings.clone(),
        secret,
        catalog: catalog.clone(),
        manager: manager.clone(),
        updates,
        data_dir: data.clone(),
        clients_file,
        runtime: runtime.handle().clone(),
        start_minimized,
    });
    platform::prepare_notifications(&data);

    let window = MainWindow::new().expect("the window opens");
    fill_store(&window, state);
    let families = Families::new(&catalog);
    let store = window.global::<Store>();
    store.set_settings(settings_view::data_of(&settings.get(), &families));
    let mut ui = Ui {
        torrents: TorrentsModel::new(&store),
        log: LogModel::new(&store),
        window: window.clone_strong(),
        families,
        dialogs: VecDeque::new(),
        text_timer: slint::Timer::default(),
        password_timer: slint::Timer::default(),
        drop_timer: slint::Timer::default(),
        dropped: Vec::new(),
        focused: true,
        hooked: false,
        clipboard: None,
    };
    ui.torrents.apply(manager.snapshot_update());
    refresh(&mut ui, None);
    let entries: Vec<LogEntryView> = log.entries().iter().map(|e| e.view()).collect();
    ui.log.append(&store, entries);
    window::apply_theme(&ui, settings.get().theme);
    ui::install(ui);
    bind(&window);
    stream_log(state);
    platform::watch_signals(&state.runtime);

    let ticking = manager.clone();
    runtime.spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(1));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            interval.tick().await;
            ticking.tick();
        }
    });

    if let Some(listener) = listener {
        single_instance::serve(listener, |launch| {
            let paths = torrent_paths(&launch.args, &launch.cwd);
            ui::post(show);
            add_paths(paths);
        });
    }

    let initial_paths = torrent_paths(&args, &cwd);
    let _ = slint::invoke_from_event_loop(move || {
        let tray = crate::tray::create();
        state.set_tray(tray);
        ui::with_ui(|ui| {
            ui.window.global::<Store>().set_tray_available(tray);
            window::update_tray(ui, &state.settings.get());
            window::first_show(ui, state);
            hook(ui);
        });
        add_paths(initial_paths);
    });
    if settings.get().start_at_login {
        // Registered again at every start, so a moved or renamed installation still starts.
        let _ = platform::autostart(true);
    }
    if settings.get().resume_torrents_on_start {
        let resuming = manager.clone();
        runtime.spawn(async move { resuming.resume_running() });
    }
    state.updates.check_on_startup(&state.runtime);
    log.info(format!(
        "RatioMaster.RUST started with {} emulated clients",
        catalog.profiles().len()
    ));

    let _ = slint::run_event_loop_until_quit();
    drop(entered);

    // The system ended the loop (Quit of the macOS menu, for example): the torrents still stop properly.
    if state.begin_stopping() {
        if let Some(ui) = ui::uninstall() {
            window::save_placement(&ui, &state.data_dir);
        }
        let _ = runtime.block_on(tokio::time::timeout(
            Duration::from_secs(15),
            window::prepare_exit(state),
        ));
    }
    drop(ui::uninstall());
    drop(window);
    runtime.shutdown_timeout(Duration::from_secs(2));
    if state.wants_restart()
        && let Ok(exe) = std::env::current_exe()
    {
        let _ = std::process::Command::new(exe).arg("--restarted").spawn();
    }
}
