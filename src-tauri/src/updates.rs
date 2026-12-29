//! The update bar: the check at start and on demand, the download with progress, the install.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use ratiomaster_app::log::LogStore;
use ratiomaster_app::settings::SettingsStore;
use ratiomaster_app::updates::{ReqwestGet, UpdateOutcome, check_for_update, release_client};
use ratiomaster_core::updates::{GitHubReleaseClient, ReleaseInfo, SemanticVersion, UpdatePlatform};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_updater::UpdaterExt;
use tokio_util::sync::CancellationToken;
use ts_rs::TS;

use crate::state::{AppState, lock};

const STALL_TIMEOUT: Duration = Duration::from_secs(30);
const STARTUP_DELAY: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Default, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "UpdateView.ts")]
pub struct UpdateView {
    pub open: bool,
    pub error: bool,
    pub title: String,
    pub message: String,
    pub busy: bool,
    pub can_cancel: bool,
    pub show_actions: bool,
    pub can_install: bool,
    /// 0 to 100.
    pub progress: f64,
    pub checking: bool,
    pub about_status: String,
    pub current_version: String,
}

pub struct UpdateController {
    app: AppHandle,
    current: SemanticVersion,
    client: Option<GitHubReleaseClient>,
    view: Mutex<UpdateView>,
    offered: Mutex<Option<ReleaseInfo>>,
    cancel: Mutex<Option<CancellationToken>>,
    log: LogStore,
    settings: Arc<SettingsStore>,
}

/// The installer this copy updates itself with.
pub fn platform() -> UpdatePlatform {
    if cfg!(windows) {
        UpdatePlatform::WindowsNsis
    } else if cfg!(target_os = "macos") {
        UpdatePlatform::MacUniversal
    } else if matches!(
        tauri::utils::platform::bundle_type(),
        Some(tauri::utils::config::BundleType::Deb)
    ) {
        UpdatePlatform::LinuxDeb
    } else {
        UpdatePlatform::LinuxAppImage
    }
}

/// Why this copy cannot replace itself; only the link to the release page is offered then.
pub fn install_blocker() -> Option<&'static str> {
    if cfg!(debug_assertions) {
        return Some("This copy runs from a build folder.");
    }
    if tauri::utils::platform::bundle_type().is_none() {
        return Some("This copy was not installed with an installer of RatioMaster.RUST.");
    }
    if cfg!(target_os = "macos") {
        let exe = std::env::current_exe()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        if exe.contains("/AppTranslocation/") || exe.starts_with("/Volumes/") {
            return Some("Move RatioMaster.RUST to the Applications folder first.");
        }
    }
    None
}

impl UpdateController {
    pub fn new(app: AppHandle, log: LogStore, settings: Arc<SettingsStore>) -> Arc<Self> {
        let current = SemanticVersion::parse(&app.package_info().version.to_string())
            .unwrap_or_else(|| SemanticVersion::parse("0.0.0").expect("valid"));
        let api = std::env::var("RATIOMASTER_UPDATE_API")
            .ok()
            .filter(|_| cfg!(debug_assertions));
        let client = ReqwestGet::new()
            .ok()
            .map(|http| release_client(Arc::new(http), api.as_deref(), platform()));
        let view = UpdateView {
            current_version: current.to_string(),
            ..UpdateView::default()
        };
        Arc::new(Self {
            app,
            current,
            client,
            view: Mutex::new(view),
            offered: Mutex::new(None),
            cancel: Mutex::new(None),
            log,
            settings,
        })
    }

    pub fn view(&self) -> UpdateView {
        lock(&self.view).clone()
    }

    fn change(&self, edit: impl FnOnce(&mut UpdateView)) {
        let view = {
            let mut view = lock(&self.view);
            edit(&mut view);
            view.clone()
        };
        let _ = self.app.emit("update:state", view);
    }

    pub fn check_on_startup(self: &Arc<Self>) {
        if !self.settings.get().check_for_updates {
            return;
        }
        let controller = self.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(STARTUP_DELAY).await;
            if controller.check(false).await {
                let version = lock(&controller.offered)
                    .as_ref()
                    .map(|r| r.version.to_string())
                    .unwrap_or_default();
                crate::window::notify(
                    &controller.app,
                    &format!("RatioMaster.RUST {version} is available"),
                    "Open RatioMaster.RUST to install it.",
                );
            }
        });
    }

    /// Returns true when a version is offered.
    pub async fn check(&self, user_initiated: bool) -> bool {
        if lock(&self.view).busy || lock(&self.view).checking {
            return false;
        }
        let Some(client) = &self.client else { return false };
        self.change(|v| {
            v.checking = true;
            v.about_status = "Checking...".into();
        });
        let settings = self.settings.get();
        let outcome = check_for_update(
            client,
            &self.current,
            settings.include_pre_releases,
            &settings.skipped_update_version,
            user_initiated,
        )
        .await;
        let message = outcome.message(&self.current);
        match &outcome {
            UpdateOutcome::UpToDate => self
                .log
                .info(format!("RatioMaster.RUST {} is up to date", self.current)),
            UpdateOutcome::Available(release) => {
                self.log.info(format!(
                    "Version {} is available (installed: {})",
                    release.version, self.current
                ));
            }
            UpdateOutcome::Failed(error) => self.log.warn(format!("Update check failed: {error}")),
            UpdateOutcome::Skipped(_) => {}
        }
        self.change(|v| {
            v.checking = false;
            v.about_status = message;
        });
        if let UpdateOutcome::Available(release) = outcome {
            self.offer(*release);
            return true;
        }
        false
    }

    fn offer(&self, release: ReleaseInfo) {
        if lock(&self.view).busy {
            return;
        }
        let blocker = install_blocker();
        let current = self.current.to_string();
        let title = format!("RatioMaster.RUST {} is available", release.version);
        *lock(&self.offered) = Some(release);
        self.change(|v| {
            v.open = true;
            v.error = false;
            v.title = title;
            v.message = match blocker {
                None => format!(
                    "You are using {current}. Installing closes RatioMaster.RUST (running torrents are stopped properly) and starts it again."
                ),
                Some(reason) => format!("You are using {current}. {reason} Download the new version from its release page."),
            };
            v.busy = false;
            v.can_cancel = false;
            v.show_actions = true;
            v.can_install = blocker.is_none();
            v.progress = 0.0;
        });
    }

    pub fn skip(&self) {
        if let Some(release) = lock(&self.offered).as_ref() {
            let version = release.version.to_string();
            self.settings.update(|s| s.skipped_update_version = version);
            self.settings.save();
        }
        self.dismiss();
    }

    pub fn dismiss(&self) {
        if !lock(&self.view).busy {
            self.change(|v| v.open = false);
        }
    }

    pub fn release_page(&self) -> Option<String> {
        lock(&self.offered).as_ref().map(|r| r.page_url.clone())
    }

    pub fn cancel(&self) {
        if let Some(token) = lock(&self.cancel).take() {
            token.cancel();
        }
    }

    pub async fn install(self: &Arc<Self>) {
        let Some(release) = lock(&self.offered).clone() else {
            return;
        };
        if install_blocker().is_some() || lock(&self.view).busy {
            return;
        }
        let version = release.version.to_string();
        self.change(|v| {
            v.busy = true;
            v.can_cancel = true;
            v.show_actions = false;
            v.error = false;
            v.title = format!("Downloading RatioMaster.RUST {version}");
            v.message = "RatioMaster.RUST restarts when the download is finished.".into();
            v.progress = 0.0;
        });
        self.log.info(format!(
            "Downloading {} ({} bytes)",
            release.asset.name, release.asset.size
        ));
        let token = CancellationToken::new();
        *lock(&self.cancel) = Some(token.clone());
        match self.download(&release, &token).await {
            Ok(Some((update, bytes))) => self.apply(update, bytes).await,
            Ok(None) => {
                self.log.info("The update download was cancelled");
                self.offer(release);
            }
            Err(message) => {
                self.log.error(format!("The update failed: {message}"));
                self.offer(release);
                self.change(|v| {
                    v.error = true;
                    v.title = "The update failed".into();
                    v.message = message;
                });
            }
        }
        lock(&self.cancel).take();
    }

    async fn download(
        &self,
        release: &ReleaseInfo,
        token: &CancellationToken,
    ) -> Result<Option<(tauri_plugin_updater::Update, Vec<u8>)>, String> {
        if !ratiomaster_core::updates::github::is_github_url(&release.latest_json_url) && !cfg!(debug_assertions) {
            return Err("The download address is not a trusted GitHub address.".into());
        }
        let endpoint = url::Url::parse(&release.latest_json_url).map_err(|e| e.to_string())?;
        let updater = self
            .app
            .updater_builder()
            .endpoints(vec![endpoint])
            .map_err(|e| e.to_string())?
            .build()
            .map_err(|e| e.to_string())?;
        let update = tokio::time::timeout(Duration::from_secs(30), updater.check())
            .await
            .map_err(|_| "GitHub did not answer in time.".to_owned())?
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "The release has no update for this system.".to_owned())?;
        let progress = Arc::new(Mutex::new((0u64, tokio::time::Instant::now())));
        let watched = progress.clone();
        let app = self.app.clone();
        let download = update.download(
            move |chunk, total| {
                let mut state = lock(&watched);
                state.0 += chunk as u64;
                state.1 = tokio::time::Instant::now();
                #[allow(clippy::cast_precision_loss)]
                let percent = total
                    .filter(|t| *t > 0)
                    .map_or(0.0, |t| (state.0 as f64 / t as f64 * 100.0).min(100.0));
                if let Some(controller) = app.try_state::<AppState>() {
                    let updates = controller.updates.clone();
                    drop(state);
                    updates.change(|v| {
                        v.progress = percent;
                        v.message = format!("{} % downloaded", percent.round());
                    });
                }
            },
            || {},
        );
        tokio::pin!(download);
        loop {
            tokio::select! {
                () = token.cancelled() => return Ok(None),
                result = &mut download => {
                    let bytes = result.map_err(|e| format!("The download failed: {e}"))?;
                    return Ok(Some((update.clone(), bytes)));
                }
                () = tokio::time::sleep(Duration::from_secs(1)) => {
                    if lock(&progress).1.elapsed() > STALL_TIMEOUT {
                        return Err("The download stalled: nothing arrived for 30 seconds.".into());
                    }
                }
            }
        }
    }

    async fn apply(&self, update: tauri_plugin_updater::Update, bytes: Vec<u8>) {
        self.change(|v| {
            v.can_cancel = false;
            v.title = "Installing the update".into();
            v.message = "RatioMaster.RUST is closing and will start again in a moment.".into();
            v.progress = 100.0;
        });
        self.log.info("Starting the installer");
        let state = self.app.state::<AppState>();
        // The Windows installer ends this process, so the torrents are stopped first.
        if cfg!(windows) {
            crate::window::prepare_exit(&self.app, &state).await;
        }
        if let Err(error) = update.install(bytes) {
            self.log.error(format!("The update failed: {error}"));
            self.change(|v| {
                v.busy = false;
                v.error = true;
                v.title = "The update failed".into();
                v.message = error.to_string();
                v.show_actions = true;
            });
            if cfg!(windows) {
                state.manager.resume_running();
            }
            return;
        }
        if !cfg!(windows) {
            crate::window::prepare_exit(&self.app, &state).await;
        }
        self.app.restart();
    }
}
