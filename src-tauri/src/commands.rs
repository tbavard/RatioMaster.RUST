//! What the web view can ask for. Every plugin is used from here, never from the page itself.

use std::path::PathBuf;

use ratiomaster_app::log::LogEntryView;
use ratiomaster_app::settings::AppSettings;
use ratiomaster_app::torrents::{AddResult, Defaults, ReorderKind, TorrentOptions, TorrentsUpdate};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_autostart::ManagerExt;
use tauri_plugin_clipboard_manager::ClipboardExt;
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;
use ts_rs::TS;

use crate::state::AppState;
use crate::updates::UpdateView;
use crate::window;

#[derive(Debug, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "CommandError.ts")]
pub struct CommandError {
    pub title: String,
    pub message: String,
}

impl CommandError {
    fn new(title: &str, message: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            message: message.into(),
        }
    }
}

type Result<T> = std::result::Result<T, CommandError>;

#[derive(Debug, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "ClientVersion.ts")]
pub struct ClientVersion {
    pub name: String,
    pub version: String,
}

#[derive(Debug, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "ClientFamily.ts")]
pub struct ClientFamily {
    pub name: String,
    pub versions: Vec<ClientVersion>,
}

#[derive(Debug, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "InitialState.ts")]
pub struct InitialState {
    pub version: String,
    pub platform: String,
    pub settings: AppSettings,
    pub proxy_password: String,
    pub password_in_file: bool,
    pub families: Vec<ClientFamily>,
    pub torrents: TorrentsUpdate,
    pub log: Vec<LogEntryView>,
    pub update: UpdateView,
    pub clients_file: String,
    pub memory_read_available: bool,
    pub tray_available: bool,
    pub accent: Option<String>,
}

fn platform() -> &'static str {
    if cfg!(windows) {
        "windows"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else {
        "linux"
    }
}

#[tauri::command]
pub fn get_initial_state(app: AppHandle, state: State<'_, AppState>) -> InitialState {
    let families = state
        .catalog
        .families()
        .iter()
        .map(|family| ClientFamily {
            name: family.name.clone(),
            versions: state
                .catalog
                .versions(family)
                .map(|p| ClientVersion {
                    name: p.name.clone(),
                    version: p.display_version().to_owned(),
                })
                .collect(),
        })
        .collect();
    InitialState {
        version: app.package_info().version.to_string(),
        platform: platform().into(),
        settings: state.settings.get(),
        proxy_password: state.secret.get(),
        password_in_file: state.secret.uses_file(),
        families,
        torrents: state.manager.snapshot_update(),
        log: state.log.entries().iter().map(|e| e.view()).collect(),
        update: state.updates.view(),
        clients_file: state.paths.clients_file.display().to_string(),
        memory_read_available: ratiomaster_app::memory::is_available(),
        tray_available: state.has_tray(),
        accent: crate::platform::accent_color(),
    }
}

#[tauri::command]
pub fn ui_ready(app: AppHandle) {
    window::first_show(&app);
}

#[tauri::command]
pub fn report_ui_error(message: String) {
    ratiomaster_app::crash_log::write("ui", &message);
}

#[tauri::command]
pub fn exit_app(app: AppHandle) {
    window::request_exit(&app);
}

fn defaults(state: &AppState) -> Defaults {
    let settings = state.settings.get();
    Defaults {
        client_name: settings.client_name,
        upload_rate_kib: settings.upload_rate_ki_b,
        download_rate_kib: settings.download_rate_ki_b,
    }
}

#[tauri::command]
pub async fn add_torrents_dialog(app: AppHandle, state: State<'_, AppState>) -> Result<AddResult> {
    let picked = app
        .dialog()
        .file()
        .add_filter("Torrent files", &["torrent"])
        .blocking_pick_files();
    let paths: Vec<PathBuf> = picked
        .unwrap_or_default()
        .into_iter()
        .filter_map(|p| p.into_path().ok())
        .collect();
    Ok(state.manager.add_files(&paths, &defaults(&state)))
}

#[tauri::command]
pub fn add_torrent_files(state: State<'_, AppState>, paths: Vec<String>) -> AddResult {
    let paths: Vec<PathBuf> = paths.into_iter().map(PathBuf::from).collect();
    state.manager.add_files(&paths, &defaults(&state))
}

#[tauri::command]
pub fn start(state: State<'_, AppState>, id: String) {
    state.manager.start(&id);
}

#[tauri::command]
pub async fn stop(state: State<'_, AppState>, id: String) -> Result<()> {
    state.manager.stop(&id, false).await;
    Ok(())
}

#[tauri::command]
pub fn announce(state: State<'_, AppState>, id: String) {
    state.manager.announce(&id);
}

#[tauri::command]
pub async fn remove(state: State<'_, AppState>, id: String) -> Result<()> {
    state.manager.remove(&id).await;
    Ok(())
}

#[tauri::command]
pub fn start_all(state: State<'_, AppState>) {
    state.manager.start_all();
}

#[tauri::command]
pub async fn stop_all(state: State<'_, AppState>) -> Result<()> {
    state.manager.stop_all(false).await;
    Ok(())
}

#[tauri::command]
pub fn announce_all(state: State<'_, AppState>) {
    state.manager.announce_all();
}

#[tauri::command]
pub async fn remove_all(state: State<'_, AppState>) -> Result<()> {
    state.manager.remove_all().await;
    Ok(())
}

#[tauri::command]
pub fn reorder(state: State<'_, AppState>, kind: ReorderKind) {
    state.manager.reorder(kind);
}

#[tauri::command]
pub fn set_torrent_options(state: State<'_, AppState>, id: String, options: TorrentOptions) -> Result<()> {
    state
        .manager
        .set_options(&id, options)
        .map_err(|m| CommandError::new("Locked while running", m))
}

#[tauri::command]
pub async fn read_identity(state: State<'_, AppState>, id: String) -> Result<()> {
    state.manager.read_identity(&id).await;
    Ok(())
}

#[tauri::command]
pub fn clear_identity(state: State<'_, AppState>, id: String) {
    state.manager.clear_identity(&id);
}

#[tauri::command]
pub fn copy_text(app: AppHandle, text: String) -> Result<()> {
    app.clipboard()
        .write_text(text)
        .map_err(|e| CommandError::new("Cannot copy", e.to_string()))
}

fn joined(lines: &[String]) -> String {
    let newline = if cfg!(windows) { "\r\n" } else { "\n" };
    let mut text = lines.join(newline);
    text.push_str(newline);
    text
}

fn ids(ids: &[String]) -> Vec<u64> {
    ids.iter().filter_map(|id| id.parse().ok()).collect()
}

#[tauri::command]
pub fn log_copy(app: AppHandle, state: State<'_, AppState>, entry_ids: Vec<String>) -> Result<()> {
    let text = joined(&state.log.lines(&ids(&entry_ids)));
    app.clipboard()
        .write_text(text)
        .map_err(|e| CommandError::new("Cannot copy", e.to_string()))
}

#[tauri::command]
pub async fn log_save(app: AppHandle, state: State<'_, AppState>, entry_ids: Vec<String>) -> Result<()> {
    let name = format!(
        "RatioMaster.RUST log {}.txt",
        chrono::Local::now().format("%Y-%m-%d %H%M")
    );
    let Some(path) = app
        .dialog()
        .file()
        .add_filter("Text file", &["txt"])
        .set_file_name(name)
        .blocking_save_file()
    else {
        return Ok(());
    };
    let path = path
        .into_path()
        .map_err(|e| CommandError::new("Cannot save the log", e.to_string()))?;
    let text = joined(&state.log.lines(&ids(&entry_ids)));
    std::fs::write(path, text).map_err(|e| CommandError::new("Cannot save the log", e.to_string()))
}

#[tauri::command]
pub fn log_clear(app: AppHandle, state: State<'_, AppState>) {
    state.log.clear();
    let _ = app.emit("log:cleared", true);
}

#[tauri::command]
pub fn update_settings(app: AppHandle, state: State<'_, AppState>, settings: AppSettings) -> Result<AppSettings> {
    let before = state.settings.get();
    let mut result = Ok(());
    let wanted_autostart = settings.start_at_login;
    state.settings.update(|current| {
        let ports = std::mem::take(&mut current.client_ports);
        let skipped = std::mem::take(&mut current.skipped_update_version);
        *current = AppSettings {
            client_ports: ports,
            skipped_update_version: skipped,
            legacy_proxy_password: None,
            legacy_start_with_windows: None,
            ..settings
        };
    });
    if wanted_autostart != before.start_at_login {
        let autolaunch = app.autolaunch();
        let changed = if wanted_autostart {
            autolaunch.enable()
        } else {
            autolaunch.disable()
        };
        if changed.is_err() {
            state.settings.update(|s| s.start_at_login = before.start_at_login);
            result = Err(CommandError::new(
                "Cannot change the start at login",
                "The system did not accept the change.",
            ));
        }
    }
    let after = state.settings.get();
    if after.theme != before.theme {
        window::apply_theme(&app, after.theme);
    }
    window::update_tray(&app, &after);
    state.settings.schedule_save();
    result.map(|()| after)
}

#[tauri::command]
pub fn set_proxy_password(state: State<'_, AppState>, password: String) -> Result<()> {
    state
        .secret
        .set(&password)
        .map_err(|m| CommandError::new("Cannot save the password", m))
}

#[tauri::command]
pub fn edit_clients_file(app: AppHandle, state: State<'_, AppState>) -> Result<()> {
    let path = &state.paths.clients_file;
    ratiomaster_app::catalog_loader::ensure_user_file(path)
        .map_err(|e| CommandError::new("Cannot open clients.json", e.to_string()))?;
    if app.opener().open_path(path.display().to_string(), None::<&str>).is_ok() {
        return Ok(());
    }
    let fallback = if cfg!(windows) {
        std::process::Command::new("notepad.exe").arg(path).spawn()
    } else if cfg!(target_os = "macos") {
        std::process::Command::new("open").arg("-t").arg(path).spawn()
    } else {
        std::process::Command::new("xdg-open").arg(path).spawn()
    };
    fallback
        .map(|_| ())
        .map_err(|e| CommandError::new("Cannot open clients.json", e.to_string()))
}

#[tauri::command]
pub async fn check_for_updates(state: State<'_, AppState>) -> Result<()> {
    state.updates.check(true).await;
    Ok(())
}

#[tauri::command]
pub async fn install_update(state: State<'_, AppState>) -> Result<()> {
    state.updates.install().await;
    Ok(())
}

#[tauri::command]
pub fn cancel_update(state: State<'_, AppState>) {
    state.updates.cancel();
}

#[tauri::command]
pub fn skip_update(state: State<'_, AppState>) {
    state.updates.skip();
}

#[tauri::command]
pub fn dismiss_update(state: State<'_, AppState>) {
    state.updates.dismiss();
}

#[tauri::command]
pub fn open_release_notes(app: AppHandle, state: State<'_, AppState>) -> Result<()> {
    let Some(page) = state.updates.release_page() else {
        return Ok(());
    };
    if !ratiomaster_core::updates::github::is_github_url(&page) {
        return Ok(());
    }
    app.opener()
        .open_url(page, None::<&str>)
        .map_err(|e| CommandError::new("Cannot open the release page", e.to_string()))
}

#[tauri::command]
pub fn open_project_page(app: AppHandle) -> Result<()> {
    app.opener()
        .open_url("https://github.com/tbavard/RatioMaster.RUST", None::<&str>)
        .map_err(|e| CommandError::new("Cannot open the page", e.to_string()))
}

#[tauri::command]
pub fn window_state(app: AppHandle) -> bool {
    app.get_webview_window(window::MAIN)
        .and_then(|w| w.is_focused().ok())
        .unwrap_or(false)
}
