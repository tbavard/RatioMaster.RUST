//! The desktop application: Tauri shell around the services of ratiomaster-app.

mod commands;
mod events;
mod platform;
mod state;
mod updates;
mod window;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ratiomaster_app::catalog_loader;
use ratiomaster_app::import;
use ratiomaster_app::library::TorrentLibrary;
use ratiomaster_app::log::LogStore;
use ratiomaster_app::secrets::{KeyringSecret, SecretStore};
use ratiomaster_app::session_factory::SessionFactory;
use ratiomaster_app::settings::{self, AppSettings, Loaded, SettingsStore};
use ratiomaster_app::torrents::{Defaults, TorrentManager};
use ratiomaster_core::net::peer_listener::PeerListenerRegistry;
use tauri::{AppHandle, Emitter, Manager, RunEvent, WindowEvent};
use tauri_plugin_autostart::ManagerExt;

use crate::state::{AppState, Paths, Phase, lock};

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

fn add_paths(app: &AppHandle, paths: &[PathBuf]) {
    if paths.is_empty() {
        return;
    }
    if let Some(state) = app.try_state::<AppState>() {
        let settings = state.settings.get();
        let defaults = Defaults {
            client_name: settings.client_name,
            upload_rate_kib: settings.upload_rate_ki_b,
            download_rate_kib: settings.download_rate_ki_b,
        };
        let result = state.manager.add_files(paths, &defaults);
        let _ = app.emit("torrents:added", result);
    }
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

fn setup(
    app: &mut tauri::App,
    start_minimized: bool,
    initial_paths: Vec<PathBuf>,
) -> Result<(), Box<dyn std::error::Error>> {
    let handle = app.handle().clone();
    let data = app.path().app_data_dir()?;
    let logs = app.path().app_log_dir()?;
    std::fs::create_dir_all(&data)?;
    ratiomaster_app::crash_log::install(logs.join("crash.log"));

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
    let events = Arc::new(events::TauriEvents { app: handle.clone() });
    let manager = TorrentManager::new(loaded, library, factory, catalog.clone(), log.clone(), events);
    let updates = updates::UpdateController::new(handle.clone(), log.clone(), settings.clone());

    app.manage(AppState {
        log: log.clone(),
        settings: settings.clone(),
        secret,
        catalog: catalog.clone(),
        manager: manager.clone(),
        updates: updates.clone(),
        paths: Paths { clients_file },
        phase: Mutex::new(Phase::Running),
        tray: Mutex::new(None),
        start_minimized,
        ui_ready: Mutex::new(false),
    });
    let tray = window::create_tray(&handle);
    *lock(&app.state::<AppState>().tray) = tray;

    let current = settings.get();
    window::apply_theme(&handle, current.theme);
    window::update_tray(&handle, &current);
    if current.start_at_login {
        // Registered again at every start, so a moved installation still starts.
        let _ = handle.autolaunch().enable();
    }
    events::stream_log(&handle, &log);
    platform::watch_session_end(&handle);

    let ticking = manager.clone();
    tauri::async_runtime::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(1));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            interval.tick().await;
            ticking.tick();
        }
    });

    add_paths(&handle, &initial_paths);
    if current.resume_torrents_on_start {
        let resuming = manager.clone();
        tauri::async_runtime::spawn(async move { resuming.resume_running() });
    }
    updates.check_on_startup();
    log.info(format!(
        "RatioMaster.RUST started with {} emulated clients",
        catalog.profiles().len()
    ));

    // Shows the window even when the page never says it is ready.
    let late = handle.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(10)).await;
        let _ = late.run_on_main_thread({
            let app = late.clone();
            move || window::first_show(&app)
        });
    });
    Ok(())
}

pub fn run() {
    let args: Vec<String> = std::env::args().collect();
    let start_minimized = args.iter().skip(1).any(|a| a.eq_ignore_ascii_case("--minimized"));
    let cwd = std::env::current_dir().unwrap_or_default();
    let initial_paths = torrent_paths(&args, &cwd);
    // Callbacks of the event loop (setup, menus, synchronous commands) start sessions and timers: give them the
    // Tokio runtime of Tauri for the whole life of the application.
    let runtime = tauri::async_runtime::handle();
    let _runtime = runtime.inner().enter();

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, argv, cwd| {
            window::restore(app);
            add_paths(app, &torrent_paths(&argv, Path::new(&cwd)));
        }))
        .plugin(
            tauri_plugin_window_state::Builder::default()
                .skip_initial_state(window::MAIN)
                .build(),
        )
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec!["--minimized"]),
        ))
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(move |app| setup(app, start_minimized, initial_paths.clone()))
        .on_window_event(|window, event| match event {
            WindowEvent::CloseRequested { api, .. } => {
                api.prevent_close();
                window::on_close_requested(window.app_handle());
            }
            WindowEvent::Resized(_) => window::on_resized(window.app_handle()),
            WindowEvent::ThemeChanged(theme) => {
                let _ = window.emit(
                    "theme:changed",
                    if *theme == tauri::Theme::Dark { "dark" } else { "light" },
                );
            }
            _ => {}
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_initial_state,
            commands::ui_ready,
            commands::report_ui_error,
            commands::exit_app,
            commands::add_torrents_dialog,
            commands::add_torrent_files,
            commands::start,
            commands::stop,
            commands::announce,
            commands::remove,
            commands::start_all,
            commands::stop_all,
            commands::announce_all,
            commands::remove_all,
            commands::reorder,
            commands::set_torrent_options,
            commands::read_identity,
            commands::clear_identity,
            commands::copy_text,
            commands::log_copy,
            commands::log_save,
            commands::log_clear,
            commands::update_settings,
            commands::set_proxy_password,
            commands::edit_clients_file,
            commands::check_for_updates,
            commands::install_update,
            commands::cancel_update,
            commands::skip_update,
            commands::dismiss_update,
            commands::open_release_notes,
            commands::open_project_page,
            commands::window_state,
        ])
        .build(tauri::generate_context!())
        .expect("error while building RatioMaster.RUST");

    app.run(|app, event| match event {
        RunEvent::ExitRequested { api, code, .. } => {
            let stopping = app.try_state::<AppState>().is_none_or(|s| s.is_stopping());
            if code.is_none() && !stopping {
                api.prevent_exit();
                window::request_exit(app);
            }
        }
        #[cfg(target_os = "macos")]
        RunEvent::Opened { urls } => {
            let paths: Vec<PathBuf> = urls.iter().filter_map(|u| u.to_file_path().ok()).collect();
            add_paths(app, &paths);
        }
        _ => {}
    });
}
