//! Reads the releases of a GitHub repository through the public REST API.

use std::sync::Arc;

use futures_util::future::BoxFuture;
use serde_json::Value;

use super::semver::SemanticVersion;

pub struct HttpResponse {
    pub status: u16,
    pub body: Vec<u8>,
}

/// A plain HTTPS GET; the application provides it, tests stub it. The error is a network message.
pub trait HttpGet: Send + Sync {
    fn get<'a>(
        &'a self,
        url: &'a str,
        headers: &'a [(&'a str, &'a str)],
    ) -> BoxFuture<'a, Result<HttpResponse, String>>;
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct UpdateError(pub String);

/// The installer this copy can update itself with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdatePlatform {
    WindowsNsis,
    LinuxAppImage,
    LinuxDeb,
    MacUniversal,
}

impl UpdatePlatform {
    /// The end of the asset name, after "RatioMaster.RUST_<version>".
    #[must_use]
    pub fn asset_suffix(self) -> &'static str {
        match self {
            UpdatePlatform::WindowsNsis => "_x64-setup.exe",
            UpdatePlatform::LinuxAppImage => "_amd64.AppImage",
            UpdatePlatform::LinuxDeb => "_amd64.deb",
            UpdatePlatform::MacUniversal => "_universal.app.tar.gz",
        }
    }

    #[must_use]
    pub fn matches(self, asset_name: &str) -> bool {
        let lower = asset_name.to_ascii_lowercase();
        lower.starts_with("ratiomaster.rust_") && lower.ends_with(&self.asset_suffix().to_ascii_lowercase())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseAsset {
    pub name: String,
    pub download_url: String,
    pub size: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseInfo {
    pub version: SemanticVersion,
    pub tag: String,
    pub is_pre_release: bool,
    pub name: String,
    pub notes: String,
    pub page_url: String,
    /// The signed update manifest the updater reads.
    pub latest_json_url: String,
    pub asset: ReleaseAsset,
}

pub struct GitHubReleaseClient {
    http: Arc<dyn HttpGet>,
    releases_url: String,
    platform: UpdatePlatform,
}

impl GitHubReleaseClient {
    #[must_use]
    pub fn new(
        http: Arc<dyn HttpGet>,
        owner: &str,
        repository: &str,
        api_base: Option<&str>,
        platform: UpdatePlatform,
    ) -> Self {
        let base = api_base.unwrap_or("https://api.github.com/");
        let base = if base.ends_with('/') {
            base.to_owned()
        } else {
            format!("{base}/")
        };
        Self {
            http,
            releases_url: format!("{base}repos/{owner}/{repository}/releases?per_page=30"),
            platform,
        }
    }

    /// The highest version that has an installer for this platform, ignoring drafts and, unless requested,
    /// pre-releases; `None` when there is no such release.
    pub async fn latest(&self, include_pre_releases: bool) -> Result<Option<ReleaseInfo>, UpdateError> {
        let Value::Array(releases) = self.releases().await? else {
            return Err(UpdateError("GitHub returned an unexpected answer.".into()));
        };
        let mut best: Option<ReleaseInfo> = None;
        for release in releases.iter().filter_map(|r| self.read(r, include_pre_releases)) {
            if best.as_ref().is_none_or(|b| release.version > b.version) {
                best = Some(release);
            }
        }
        Ok(best)
    }

    fn read(&self, release: &Value, include_pre_releases: bool) -> Option<ReleaseInfo> {
        let flag = |name: &str| release.get(name).and_then(Value::as_bool) == Some(true);
        if flag("draft") || (flag("prerelease") && !include_pre_releases) {
            return None;
        }
        let text = |value: &Value, name: &str| value.get(name).and_then(Value::as_str).map(str::to_owned);
        let tag = text(release, "tag_name")?;
        let version = SemanticVersion::parse(&tag)?;
        let page_url = text(release, "html_url").filter(|u| url::Url::parse(u).is_ok())?;
        let assets = release.get("assets")?.as_array()?;
        let url_of = |asset: &Value| text(asset, "browser_download_url").filter(|u| url::Url::parse(u).is_ok());
        let latest_json_url = assets
            .iter()
            .find(|a| text(a, "name").is_some_and(|n| n.eq_ignore_ascii_case("latest.json")))
            .and_then(url_of)?;
        let asset = assets.iter().find_map(|asset| {
            let name = text(asset, "name").filter(|n| self.platform.matches(n))?;
            let download_url = url_of(asset)?;
            let size = asset.get("size").and_then(Value::as_i64).unwrap_or(0);
            Some(ReleaseAsset {
                name,
                download_url,
                size,
            })
        })?;
        Some(ReleaseInfo {
            version,
            is_pre_release: flag("prerelease"),
            name: text(release, "name")
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| tag.clone()),
            notes: text(release, "body").unwrap_or_default(),
            tag,
            page_url,
            latest_json_url,
            asset,
        })
    }

    async fn releases(&self) -> Result<Value, UpdateError> {
        let headers = [
            ("User-Agent", "RatioMaster-Updater/1.0"),
            ("Accept", "application/vnd.github+json"),
            ("X-GitHub-Api-Version", "2022-11-28"),
        ];
        let response = self
            .http
            .get(&self.releases_url, &headers)
            .await
            .map_err(|e| UpdateError(format!("Could not reach GitHub: {e}")))?;
        match response.status {
            404 => return Ok(Value::Array(Vec::new())),
            403 | 429 => {
                return Err(UpdateError(
                    "GitHub is limiting requests right now. Try again later.".into(),
                ));
            }
            status if !(200..300).contains(&status) => return Err(UpdateError(format!("GitHub answered {status}."))),
            _ => {}
        }
        serde_json::from_slice(&response.body)
            .map_err(|_| UpdateError("GitHub returned data that could not be read.".into()))
    }
}

/// Returns the release to offer, or `None` when the installed version is the newest one.
/// A user running a pre-release is always offered pre-releases too.
pub async fn check(
    client: &GitHubReleaseClient,
    current: &SemanticVersion,
    include_pre_releases: bool,
) -> Result<Option<ReleaseInfo>, UpdateError> {
    let latest = client.latest(include_pre_releases || current.is_pre_release()).await?;
    Ok(latest.filter(|release| release.version > *current))
}

/// Only HTTPS addresses served by GitHub are trusted for downloads.
#[must_use]
pub fn is_github_url(address: &str) -> bool {
    let Ok(url) = url::Url::parse(address) else {
        return false;
    };
    let host = url.host_str().unwrap_or("").to_ascii_lowercase();
    url.scheme() == "https" && (host == "github.com" || host.ends_with(".githubusercontent.com"))
}
