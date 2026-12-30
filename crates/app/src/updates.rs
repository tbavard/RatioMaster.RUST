//! When to offer a new version: the startup check, the manual check, skipped versions and pre-releases.

use std::sync::Arc;
use std::time::Duration;

use futures_util::future::BoxFuture;
use ratiomaster_core::updates::{GitHubReleaseClient, HttpGet, HttpResponse, ReleaseInfo, SemanticVersion, check};

pub const OWNER: &str = "tbavard";
pub const REPOSITORY: &str = "RatioMaster.RUST";
const CHECK_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateOutcome {
    UpToDate,
    Available(Box<ReleaseInfo>),
    Skipped(Box<ReleaseInfo>),
    Failed(String),
}

impl UpdateOutcome {
    /// The sentence shown on the About page.
    #[must_use]
    pub fn message(&self, current: &SemanticVersion) -> String {
        match self {
            UpdateOutcome::UpToDate => format!("You have the latest version ({current})."),
            UpdateOutcome::Available(release) => format!("Version {} is available.", release.version),
            UpdateOutcome::Skipped(release) => format!("Version {} was skipped.", release.version),
            UpdateOutcome::Failed(message) => message.clone(),
        }
    }
}

/// Looks for a newer release. A skipped version stays silent at startup but is offered when the user asks.
pub async fn check_for_update(
    client: &GitHubReleaseClient,
    current: &SemanticVersion,
    include_pre_releases: bool,
    skipped_version: &str,
    user_initiated: bool,
) -> UpdateOutcome {
    match tokio::time::timeout(CHECK_TIMEOUT, check(client, current, include_pre_releases)).await {
        Err(_) => UpdateOutcome::Failed("The update check timed out.".into()),
        Ok(Err(error)) => UpdateOutcome::Failed(error.0),
        Ok(Ok(None)) => UpdateOutcome::UpToDate,
        Ok(Ok(Some(release))) if !user_initiated && release.version.to_string() == skipped_version => {
            UpdateOutcome::Skipped(Box::new(release))
        }
        Ok(Ok(Some(release))) => UpdateOutcome::Available(Box::new(release)),
    }
}

/// HTTPS GET through reqwest, with the same TLS settings as the trackers.
pub struct ReqwestGet {
    client: reqwest::Client,
}

impl ReqwestGet {
    pub fn new() -> Result<Self, String> {
        let tls = ratiomaster_core::tracker::tls::client_config(false)?;
        let client = reqwest::Client::builder()
            .use_preconfigured_tls((*tls).clone())
            .timeout(CHECK_TIMEOUT)
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Self { client })
    }
}

/// The client that downloads an installer: same TLS settings, no limit on the whole transfer.
pub fn download_client() -> Result<reqwest::Client, String> {
    let tls = ratiomaster_core::tracker::tls::client_config(false)?;
    reqwest::Client::builder()
        .use_preconfigured_tls((*tls).clone())
        .connect_timeout(CHECK_TIMEOUT)
        .user_agent("RatioMaster.RUST")
        .build()
        .map_err(|e| e.to_string())
}

impl HttpGet for ReqwestGet {
    fn get<'a>(
        &'a self,
        url: &'a str,
        headers: &'a [(&'a str, &'a str)],
    ) -> BoxFuture<'a, Result<HttpResponse, String>> {
        Box::pin(async move {
            let mut request = self.client.get(url);
            for (name, value) in headers {
                request = request.header(*name, *value);
            }
            let response = request.send().await.map_err(|e| e.without_url().to_string())?;
            let status = response.status().as_u16();
            let body = response
                .bytes()
                .await
                .map_err(|e| e.without_url().to_string())?
                .to_vec();
            Ok(HttpResponse { status, body })
        })
    }
}

#[must_use]
pub fn release_client(
    http: Arc<dyn HttpGet>,
    api_base: Option<&str>,
    platform: ratiomaster_core::updates::UpdatePlatform,
) -> GitHubReleaseClient {
    GitHubReleaseClient::new(http, OWNER, REPOSITORY, api_base, platform)
}
