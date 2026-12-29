use std::sync::{Arc, Mutex};

use futures_util::future::BoxFuture;
use ratiomaster_core::updates::github::is_github_url;
use ratiomaster_core::updates::{GitHubReleaseClient, HttpGet, HttpResponse, SemanticVersion, UpdatePlatform, check};
use rstest::rstest;

type Respond = Box<dyn Fn() -> Result<HttpResponse, String> + Send + Sync>;

type Recorded = Vec<(String, Vec<(String, String)>)>;

struct Stub {
    respond: Respond,
    requests: Mutex<Recorded>,
}

impl HttpGet for Stub {
    fn get<'a>(
        &'a self,
        url: &'a str,
        headers: &'a [(&'a str, &'a str)],
    ) -> BoxFuture<'a, Result<HttpResponse, String>> {
        let headers = headers
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        self.requests.lock().unwrap().push((url.to_owned(), headers));
        let result = (self.respond)();
        Box::pin(async move { result })
    }
}

fn stub(respond: impl Fn() -> Result<HttpResponse, String> + Send + Sync + 'static) -> Arc<Stub> {
    Arc::new(Stub {
        respond: Box::new(respond),
        requests: Mutex::new(Vec::new()),
    })
}

fn json(body: String) -> Arc<Stub> {
    stub(move || {
        Ok(HttpResponse {
            status: 200,
            body: body.clone().into_bytes(),
        })
    })
}

fn status(code: u16) -> Arc<Stub> {
    stub(move || {
        Ok(HttpResponse {
            status: code,
            body: Vec::new(),
        })
    })
}

fn asset(name: &str, tag: &str, size: i64) -> String {
    format!(
        r#"{{"name":"{name}","size":{size},"browser_download_url":"https://github.com/tbavard/RatioMaster.RUST/releases/download/{tag}/{name}"}}"#
    )
}

fn default_assets(tag: &str) -> String {
    let version = tag.trim_start_matches('v');
    format!(
        "{},{},{}",
        asset("latest.json", tag, 900),
        asset(&format!("RatioMaster.RUST_{version}_x64-setup.exe"), tag, 6_000_000),
        asset(&format!("RatioMaster.RUST_{version}_amd64.AppImage"), tag, 80_000_000)
    )
}

fn release(tag: &str, prerelease: bool, draft: bool, assets: Option<String>) -> String {
    let version = tag.trim_start_matches('v');
    format!(
        r#"{{"tag_name":"{tag}","name":"RatioMaster.RUST {version}","draft":{draft},"prerelease":{prerelease},"body":"Notes","html_url":"https://github.com/tbavard/RatioMaster.RUST/releases/tag/{tag}","assets":[{}]}}"#,
        assets.unwrap_or_else(|| default_assets(tag))
    )
}

fn stable(tag: &str) -> String {
    release(tag, false, false, None)
}

fn list(releases: &[String]) -> String {
    format!("[{}]", releases.join(","))
}

fn client(http: Arc<Stub>) -> GitHubReleaseClient {
    GitHubReleaseClient::new(http, "tbavard", "RatioMaster.RUST", None, UpdatePlatform::WindowsNsis)
}

#[tokio::test]
async fn picks_the_highest_stable_release_and_ignores_drafts_and_pre_releases() {
    let http = json(list(&[
        release("v2.1.0", false, true, None),
        stable("v2.0.1"),
        release("v2.2.0-beta.1", true, false, None),
        stable("v2.0.0"),
    ]));
    let latest = client(http).latest(false).await.unwrap().unwrap();
    assert_eq!(latest.version.to_string(), "2.0.1");
    assert!(!latest.is_pre_release);
}

#[tokio::test]
async fn can_include_pre_releases() {
    let http = json(list(&[stable("v2.0.0"), release("v2.1.0-beta.2", true, false, None)]));
    let latest = client(http).latest(true).await.unwrap().unwrap();
    assert_eq!(latest.version.to_string(), "2.1.0-beta.2");
    assert!(latest.is_pre_release);
}

#[tokio::test]
async fn does_not_rely_on_the_order_of_the_list() {
    let http = json(list(&[stable("v1.0.0"), stable("v2.0.0"), stable("v1.5.0")]));
    assert_eq!(
        client(http).latest(false).await.unwrap().unwrap().version.to_string(),
        "2.0.0"
    );
}

#[tokio::test]
async fn reads_the_details_of_the_release_its_manifest_and_its_installer() {
    let latest = client(json(list(&[stable("v2.0.0")])))
        .latest(false)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(latest.tag, "v2.0.0");
    assert_eq!(latest.name, "RatioMaster.RUST 2.0.0");
    assert_eq!(latest.notes, "Notes");
    assert_eq!(
        latest.page_url,
        "https://github.com/tbavard/RatioMaster.RUST/releases/tag/v2.0.0"
    );
    assert_eq!(
        latest.latest_json_url,
        "https://github.com/tbavard/RatioMaster.RUST/releases/download/v2.0.0/latest.json"
    );
    assert_eq!(latest.asset.name, "RatioMaster.RUST_2.0.0_x64-setup.exe");
    assert_eq!(latest.asset.size, 6_000_000);
}

#[rstest]
#[case(UpdatePlatform::WindowsNsis, "RatioMaster.RUST_2.0.0_x64-setup.exe")]
#[case(UpdatePlatform::LinuxAppImage, "RatioMaster.RUST_2.0.0_amd64.AppImage")]
#[tokio::test]
async fn picks_the_installer_of_the_platform(#[case] platform: UpdatePlatform, #[case] expected: &str) {
    let http = json(list(&[stable("v2.0.0")]));
    let client = GitHubReleaseClient::new(http, "o", "r", None, platform);
    assert_eq!(client.latest(false).await.unwrap().unwrap().asset.name, expected);
}

#[tokio::test]
async fn skips_releases_without_an_installer_for_this_platform_or_a_manifest() {
    let mac_only = format!(
        "{},{}",
        asset("latest.json", "v4.0.0", 1),
        asset("RatioMaster.RUST_4.0.0_universal.app.tar.gz", "v4.0.0", 1)
    );
    let no_manifest = asset("RatioMaster.RUST_3.5.0_x64-setup.exe", "v3.5.0", 1);
    let http = json(list(&[
        release("v4.0.0", false, false, Some(mac_only)),
        release("v3.5.0", false, false, Some(no_manifest)),
        release("v3.0.0", false, false, Some(asset("source.tar.gz", "v3.0.0", 1))),
        stable("nightly"),
        stable("v1.0.0"),
    ]));
    assert_eq!(
        client(http).latest(false).await.unwrap().unwrap().version.to_string(),
        "1.0.0"
    );
}

#[tokio::test]
async fn returns_none_when_there_is_nothing_to_offer() {
    assert!(client(json(list(&[]))).latest(true).await.unwrap().is_none());
}

#[tokio::test]
async fn a_missing_repository_or_no_releases_is_not_an_error() {
    assert!(client(status(404)).latest(true).await.unwrap().is_none());
}

#[rstest]
#[case(403)]
#[case(429)]
#[tokio::test]
async fn reports_rate_limiting(#[case] code: u16) {
    assert!(
        client(status(code))
            .latest(false)
            .await
            .unwrap_err()
            .0
            .contains("limiting")
    );
}

#[tokio::test]
async fn reports_server_errors() {
    assert_eq!(
        client(status(500)).latest(false).await.unwrap_err().0,
        "GitHub answered 500."
    );
}

#[tokio::test]
async fn reports_network_failures() {
    let error = client(stub(|| Err("no network".into())))
        .latest(false)
        .await
        .unwrap_err();
    assert_eq!(error.0, "Could not reach GitHub: no network");
}

#[rstest]
#[case("<html>oops</html>")]
#[case(r#"{"message":"object instead of a list"}"#)]
#[tokio::test]
async fn reports_answers_that_are_not_a_release_list(#[case] body: &str) {
    assert!(client(json(body.to_owned())).latest(false).await.is_err());
}

#[tokio::test]
async fn identifies_itself_as_github_requires() {
    let http = json(list(&[]));
    client(http.clone()).latest(false).await.unwrap();
    let requests = http.requests.lock().unwrap();
    assert_eq!(
        requests[0].0,
        "https://api.github.com/repos/tbavard/RatioMaster.RUST/releases?per_page=30"
    );
    let headers = &requests[0].1;
    assert!(
        headers
            .iter()
            .any(|(k, v)| k == "User-Agent" && v.contains("RatioMaster-Updater"))
    );
    assert!(
        headers
            .iter()
            .any(|(k, v)| k == "Accept" && v == "application/vnd.github+json")
    );
}

#[rstest]
#[case("http://127.0.0.1:8099")]
#[case("http://127.0.0.1:8099/")]
#[tokio::test]
async fn the_api_address_can_be_replaced(#[case] base: &str) {
    let http = json(list(&[]));
    GitHubReleaseClient::new(
        http.clone(),
        "tbavard",
        "RatioMaster.RUST",
        Some(base),
        UpdatePlatform::WindowsNsis,
    )
    .latest(false)
    .await
    .unwrap();
    assert_eq!(
        http.requests.lock().unwrap()[0].0,
        "http://127.0.0.1:8099/repos/tbavard/RatioMaster.RUST/releases?per_page=30"
    );
}

fn v(text: &str) -> SemanticVersion {
    text.parse().unwrap()
}

#[tokio::test]
async fn offers_a_newer_release() {
    let update = check(&client(json(list(&[stable("v2.1.0")]))), &v("2.0.0"), false)
        .await
        .unwrap();
    assert_eq!(update.unwrap().version.to_string(), "2.1.0");
}

#[rstest]
#[case("2.1.0")]
#[case("3.0.0")]
#[tokio::test]
async fn offers_nothing_when_up_to_date_or_ahead(#[case] installed: &str) {
    assert!(
        check(&client(json(list(&[stable("v2.1.0")]))), &v(installed), false)
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn hides_pre_releases_from_users_on_a_stable_version() {
    let releases = list(&[release("v2.1.0-beta.1", true, false, None)]);
    assert!(
        check(&client(json(releases.clone())), &v("2.0.0"), false)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        check(&client(json(releases)), &v("2.0.0"), true)
            .await
            .unwrap()
            .is_some()
    );
}

#[tokio::test]
async fn users_on_a_pre_release_always_see_newer_pre_releases() {
    let releases = list(&[release("v2.0.0-beta.2", true, false, None)]);
    assert!(
        check(&client(json(releases)), &v("2.0.0-beta.1"), false)
            .await
            .unwrap()
            .is_some()
    );
}

#[tokio::test]
async fn the_final_release_is_offered_to_users_on_its_beta() {
    let update = check(&client(json(list(&[stable("v2.0.0")]))), &v("2.0.0-beta.1"), false)
        .await
        .unwrap();
    assert_eq!(update.unwrap().version.to_string(), "2.0.0");
}

#[rstest]
#[case("https://github.com/tbavard/RatioMaster.RUST/releases/download/v1/latest.json", true)]
#[case("https://release-assets.githubusercontent.com/x", true)]
#[case("http://github.com/x", false)]
#[case("https://example.com/x", false)]
#[case("https://github.com.evil.example/x", false)]
#[case("https://notgithub.com/x", false)]
fn only_github_https_addresses_are_trusted(#[case] address: &str, #[case] expected: bool) {
    assert_eq!(is_github_url(address), expected);
}
