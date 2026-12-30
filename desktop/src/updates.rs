//! The update bar: the check at start and on demand, the download with progress, the install.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use ratiomaster_app::log::LogStore;
use ratiomaster_app::settings::SettingsStore;
use ratiomaster_app::updates::{ReqwestGet, UpdateOutcome, check_for_update, download_client, release_client};
use ratiomaster_core::updates::github::is_github_url;
use ratiomaster_core::updates::{GitHubReleaseClient, ReleaseInfo, SemanticVersion};
use tokio_util::sync::CancellationToken;

use crate::install::{self, Installed};
use crate::state::lock;
use crate::{UpdateBar, ui};

const STALL_TIMEOUT: Duration = Duration::from_secs(30);
const STARTUP_DELAY: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Default)]
pub struct UpdateView {
    pub open: bool,
    pub error: bool,
    pub title: String,
    pub message: String,
    pub busy: bool,
    pub can_cancel: bool,
    pub show_actions: bool,
    pub can_install: bool,
    pub progress: f64,
    pub checking: bool,
    pub about_status: String,
}

impl UpdateView {
    #[allow(clippy::cast_possible_truncation)]
    pub fn bar(&self) -> UpdateBar {
        UpdateBar {
            open: self.open,
            error: self.error,
            title: self.title.as_str().into(),
            message: self.message.as_str().into(),
            busy: self.busy,
            can_cancel: self.can_cancel,
            show_actions: self.show_actions,
            can_install: self.can_install,
            progress: self.progress as f32,
            checking: self.checking,
            about_status: self.about_status.as_str().into(),
        }
    }
}

pub struct UpdateController {
    current: SemanticVersion,
    client: Option<GitHubReleaseClient>,
    view: Mutex<UpdateView>,
    offered: Mutex<Option<ReleaseInfo>>,
    cancel: Mutex<Option<CancellationToken>>,
    log: LogStore,
    settings: Arc<SettingsStore>,
}

impl UpdateController {
    pub fn new(log: LogStore, settings: Arc<SettingsStore>) -> Arc<Self> {
        let current = SemanticVersion::parse(env!("CARGO_PKG_VERSION"))
            .unwrap_or_else(|| SemanticVersion::parse("0.0.0").expect("valid"));
        let api = std::env::var("RATIOMASTER_UPDATE_API")
            .ok()
            .filter(|_| cfg!(debug_assertions));
        let client = ReqwestGet::new()
            .ok()
            .map(|http| release_client(Arc::new(http), api.as_deref(), install::platform()));
        Arc::new(Self {
            current,
            client,
            view: Mutex::new(UpdateView::default()),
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
        let bar = {
            let mut view = lock(&self.view);
            edit(&mut view);
            view.bar()
        };
        ui::post(move |ui| ui.store().set_update(bar));
    }

    pub fn check_on_startup(self: &Arc<Self>, runtime: &tokio::runtime::Handle) {
        if !self.settings.get().check_for_updates {
            return;
        }
        let controller = self.clone();
        runtime.spawn(async move {
            tokio::time::sleep(STARTUP_DELAY).await;
            if controller.check(false).await {
                let version = lock(&controller.offered)
                    .as_ref()
                    .map(|r| r.version.to_string())
                    .unwrap_or_default();
                ui::post(move |ui| {
                    crate::window::notify(
                        ui,
                        &format!("RatioMaster.RUST {version} is available"),
                        "Open RatioMaster.RUST to install it.",
                    );
                });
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
            UpdateOutcome::Available(release) => self.log.info(format!(
                "Version {} is available (installed: {})",
                release.version, self.current
            )),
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
        let blocker = install::blocker().or_else(|| {
            install::not_installed().then_some("This copy was not installed with an installer of RatioMaster.RUST.")
        });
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
                Some(reason) => {
                    format!("You are using {current}. {reason} Download the new version from its release page.")
                }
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
        let Some(format) = install::current() else { return };
        if install::blocker().is_some() || lock(&self.view).busy {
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
            Ok(Some(data)) => self.apply(&format, &version, &data).await,
            Ok(None) => {
                self.log.info("The update download was cancelled");
                self.offer(release);
            }
            Err(message) => self.failed(release, message),
        }
        lock(&self.cancel).take();
    }

    fn failed(&self, release: ReleaseInfo, message: String) {
        self.log.error(format!("The update failed: {message}"));
        self.offer(release);
        self.change(|v| {
            v.error = true;
            v.title = "The update failed".into();
            v.message = message;
        });
    }

    async fn download(&self, release: &ReleaseInfo, token: &CancellationToken) -> Result<Option<Vec<u8>>, String> {
        let url = &release.asset.download_url;
        if !is_github_url(url) && !cfg!(debug_assertions) {
            return Err("The download address is not a trusted GitHub address.".into());
        }
        let client = download_client()?;
        let signature = tokio::time::timeout(STALL_TIMEOUT, async {
            client
                .get(format!("{url}.sig"))
                .send()
                .await
                .and_then(reqwest::Response::error_for_status)?
                .text()
                .await
        })
        .await
        .map_err(|_| "GitHub did not answer in time.".to_owned())?
        .map_err(|e| format!("The signature of the update is missing: {}", e.without_url()))?;

        let mut response = tokio::time::timeout(STALL_TIMEOUT, client.get(url).send())
            .await
            .map_err(|_| "GitHub did not answer in time.".to_owned())?
            .and_then(reqwest::Response::error_for_status)
            .map_err(|e| format!("The download failed: {}", e.without_url()))?;
        let total = response
            .content_length()
            .or_else(|| u64::try_from(release.asset.size).ok())
            .filter(|t| *t > 0);
        let mut data = Vec::new();
        let mut shown = -1.0;
        loop {
            let chunk = tokio::select! {
                () = token.cancelled() => return Ok(None),
                chunk = tokio::time::timeout(STALL_TIMEOUT, response.chunk()) => chunk,
            };
            let chunk = chunk
                .map_err(|_| "The download stalled: nothing arrived for 30 seconds.".to_owned())?
                .map_err(|e| format!("The download failed: {}", e.without_url()))?;
            let Some(chunk) = chunk else { break };
            data.extend_from_slice(&chunk);
            #[allow(clippy::cast_precision_loss)]
            let percent = total.map_or(0.0, |t| (data.len() as f64 / t as f64 * 100.0).min(100.0));
            if percent.round() > shown {
                shown = percent.round();
                self.change(|v| {
                    v.progress = percent;
                    v.message = format!("{shown} % downloaded");
                });
            }
        }
        install::verify(&data, &signature)?;
        Ok(Some(data))
    }

    async fn apply(&self, format: &install::Format, version: &str, data: &[u8]) {
        self.change(|v| {
            v.can_cancel = false;
            v.title = "Installing the update".into();
            v.message = "RatioMaster.RUST is closing and will start again in a moment.".into();
            v.progress = 100.0;
        });
        self.log.info("Starting the installer");
        let Some(state) = crate::state::get() else { return };
        if !state.begin_stopping() {
            return;
        }
        // The Windows installer replaces the running files, so the torrents are stopped first.
        if cfg!(windows) {
            crate::window::prepare_exit(state).await;
        }
        match install::install(format, version, data) {
            Ok(Installed::InstallerRuns) => crate::window::quit(),
            Ok(Installed::Restart) => {
                crate::window::prepare_exit(state).await;
                state.request_restart();
                crate::window::quit();
            }
            Err(error) => {
                self.log.error(format!("The update failed: {error}"));
                self.change(|v| {
                    v.busy = false;
                    v.error = true;
                    v.title = "The update failed".into();
                    v.message = error;
                    v.show_actions = true;
                });
                if cfg!(windows) {
                    crate::window::cancel_exit(state);
                } else {
                    state.end_stopping();
                }
            }
        }
    }
}
