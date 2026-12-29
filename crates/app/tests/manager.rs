use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures_util::future::BoxFuture;
use ratiomaster_app::library::TorrentLibrary;
use ratiomaster_app::log::LogStore;
use ratiomaster_app::secrets::MemorySecret;
use ratiomaster_app::session_factory::SessionFactory;
use ratiomaster_app::settings::{AppSettings, SettingsStore};
use ratiomaster_app::torrents::{Defaults, ManagerEvents, ReorderKind, TorrentManager, TorrentStatus, TorrentsUpdate};
use ratiomaster_app::updates::{UpdateOutcome, check_for_update};
use ratiomaster_core::clients::ClientCatalog;
use ratiomaster_core::net::peer_listener::PeerListenerRegistry;
use ratiomaster_core::updates::{GitHubReleaseClient, HttpGet, HttpResponse, SemanticVersion, UpdatePlatform};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

#[derive(Default)]
struct Events {
    updates: Mutex<Vec<TorrentsUpdate>>,
    notifications: Mutex<Vec<String>>,
}

impl ManagerEvents for Events {
    fn torrents_changed(&self, update: TorrentsUpdate) {
        self.updates.lock().unwrap().push(update);
    }

    fn run_ended(&self, title: &str, body: &str, _warning: bool) {
        self.notifications.lock().unwrap().push(format!("{title}: {body}"));
    }
}

/// A tracker on 127.0.0.1 that answers every announce with the given body.
async fn tracker(body: &'static str) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let mut buffer = [0u8; 4096];
            let _ = stream.read(&mut buffer).await;
            let answer = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}", body.len());
            let _ = stream.write_all(answer.as_bytes()).await;
        }
    });
    port
}

fn torrent_file(dir: &Path, name: &str, port: u16) -> std::path::PathBuf {
    let announce = format!("http://127.0.0.1:{port}/announce");
    let mut data = format!(
        "d8:announce{}:{announce}4:infod6:lengthi1000000e4:name{}:{name}12:piece lengthi16384e6:pieces20:",
        announce.len(),
        name.len()
    )
    .into_bytes();
    data.extend_from_slice(&[0; 20]);
    data.extend_from_slice(b"ee");
    let path = dir.join(format!("{name}.torrent"));
    std::fs::write(&path, data).unwrap();
    path
}

fn manager(dir: &Path, events: Arc<Events>) -> Arc<TorrentManager> {
    let log = LogStore::new();
    let catalog = Arc::new(ClientCatalog::load_default());
    let settings = SettingsStore::new(
        dir.join("settings.json"),
        AppSettings {
            request_scrape: false,
            ..AppSettings::default()
        },
        log.clone(),
    );
    let factory = SessionFactory {
        settings,
        catalog: catalog.clone(),
        secret: Arc::new(MemorySecret::default()),
        log: log.clone(),
        listeners: PeerListenerRegistry::new(),
    };
    let library = TorrentLibrary::new(dir.to_path_buf(), log.clone());
    let loaded = library.load_all();
    TorrentManager::new(loaded, library, factory, catalog, log, events)
}

fn defaults() -> Defaults {
    Defaults {
        client_name: "qBittorrent 5.3.1".into(),
        upload_rate_kib: 200,
        download_rate_kib: 25,
    }
}

async fn wait_until(condition: impl Fn() -> bool) {
    let start = Instant::now();
    while !condition() {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "Condition was not met in time."
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

#[tokio::test]
async fn a_torrent_is_added_started_stopped_and_kept_across_restarts() {
    let dir = TempDir::new().unwrap();
    let port = tracker("d8:completei3e10:incompletei2e8:intervali1800ee").await;
    let events = Arc::new(Events::default());
    let manager = manager(dir.path(), events.clone());
    let file = torrent_file(dir.path(), "Ubuntu", port);
    let added = manager.add_files(std::slice::from_ref(&file), &defaults());
    let id = added.select_id.unwrap();
    assert_eq!(manager.views()[0].status_line, "Not started");
    assert_eq!(
        manager.views()[0].sub_line,
        "977 KiB  \u{b7}  127.0.0.1  \u{b7}  qBittorrent 5.3.1"
    );

    let again = manager.add_files(&[file], &defaults());
    assert_eq!(again.select_id.as_deref(), Some(id.as_str()));
    assert_eq!(manager.len(), 1);

    manager.start(&id);
    wait_until(|| manager.views()[0].status == TorrentStatus::Active && manager.views()[0].swarm_text == "3 / 2").await;
    let view = manager.views().remove(0);
    assert!(view.status_line.starts_with("Running \u{b7} next announce in "));
    assert!(view.is_running);
    assert!(!view.can_start);

    manager.stop(&id, true).await;
    let view = manager.views().remove(0);
    assert_eq!(view.status, TorrentStatus::Stopped);
    assert_eq!(view.status_label, "Stopped");
    manager.save_now();

    let loaded = TorrentLibrary::new(dir.path().to_path_buf(), LogStore::new()).load_all();
    assert_eq!(loaded.len(), 1);
    assert!(loaded[0].entry.was_running);
    assert!(!events.updates.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_refusal_is_reported_and_notified() {
    let dir = TempDir::new().unwrap();
    let port = tracker("d14:failure reason14:not registerede").await;
    let events = Arc::new(Events::default());
    let manager = manager(dir.path(), events.clone());
    let id = manager
        .add_files(&[torrent_file(dir.path(), "Debian", port)], &defaults())
        .select_id
        .unwrap();
    manager.start(&id);
    wait_until(|| {
        manager.tick();
        manager.views()[0].status == TorrentStatus::Refused
    })
    .await;
    let view = manager.views().remove(0);
    assert_eq!(view.status_label, "Refused");
    assert_eq!(view.error_title, "The tracker refused this torrent");
    assert_eq!(view.error_text, "not registered");
    assert_eq!(manager.totals().errors, 1);
    assert_eq!(
        events.notifications.lock().unwrap().as_slice(),
        ["Torrent refused: Debian: not registered"]
    );
}

#[tokio::test]
async fn options_other_than_the_speeds_are_locked_while_running() {
    let dir = TempDir::new().unwrap();
    let port = tracker("d8:intervali1800ee").await;
    let manager = manager(dir.path(), Arc::new(Events::default()));
    let id = manager
        .add_files(&[torrent_file(dir.path(), "Arch", port)], &defaults())
        .select_id
        .unwrap();
    manager.start(&id);
    wait_until(|| manager.views()[0].status == TorrentStatus::Active).await;
    let mut options = manager.views()[0].options.clone();
    options.upload_rate_kib = 50.0;
    manager.set_options(&id, options.clone()).unwrap();
    assert!((manager.views()[0].options.upload_rate_kib - 50.0).abs() < f64::EPSILON);
    options.client_name = "Deluge 2.2.0".into();
    assert_eq!(
        manager.set_options(&id, options).unwrap_err(),
        "Stop the torrent to modify these options"
    );
    manager.stop(&id, false).await;
}

#[tokio::test]
async fn the_list_can_be_reordered_and_emptied() {
    let dir = TempDir::new().unwrap();
    let manager = manager(dir.path(), Arc::new(Events::default()));
    for name in ["b", "C", "a"] {
        manager.add_files(&[torrent_file(dir.path(), name, 1)], &defaults());
    }
    manager.reorder(ReorderKind::NameAz);
    assert_eq!(
        manager.views().iter().map(|v| v.name.as_str()).collect::<Vec<_>>(),
        ["a", "b", "C"]
    );
    manager.reorder(ReorderKind::NameZa);
    assert_eq!(manager.views()[0].name, "C");
    assert_eq!(manager.totals().stopped, 3);
    manager.remove_all().await;
    assert!(manager.is_empty());
}

#[tokio::test]
async fn reading_a_client_that_is_not_running_says_so() {
    let dir = TempDir::new().unwrap();
    let manager = manager(dir.path(), Arc::new(Events::default()));
    let id = manager
        .add_files(&[torrent_file(dir.path(), "x", 1)], &defaults())
        .select_id
        .unwrap();
    let mut options = manager.views()[0].options.clone();
    options.client_name = "qBittorrent 5.3.1".into();
    manager.set_options(&id, options).unwrap();
    manager.read_identity(&id).await;
    assert_eq!(
        manager.views()[0].identity_status,
        "qBittorrent 5.3.1 cannot be read from memory."
    );
    manager.clear_identity(&id);
    assert_eq!(
        manager.views()[0].identity_status,
        "A new identity will be generated at every start."
    );
}

struct Releases(String);

impl HttpGet for Releases {
    fn get<'a>(
        &'a self,
        _url: &'a str,
        _headers: &'a [(&'a str, &'a str)],
    ) -> BoxFuture<'a, Result<HttpResponse, String>> {
        let body = self.0.clone().into_bytes();
        Box::pin(async move { Ok(HttpResponse { status: 200, body }) })
    }
}

fn release_list(tag: &str, prerelease: bool) -> String {
    let version = tag.trim_start_matches('v');
    let asset = |name: String| {
        format!(
            r#"{{"name":"{name}","size":1,"browser_download_url":"https://github.com/tbavard/RatioMaster.RUST/releases/download/{tag}/{name}"}}"#
        )
    };
    format!(
        r#"[{{"tag_name":"{tag}","name":"","draft":false,"prerelease":{prerelease},"body":"","html_url":"https://github.com/tbavard/RatioMaster.RUST/releases/tag/{tag}","assets":[{},{}]}}]"#,
        asset("latest.json".into()),
        asset(format!("RatioMaster.RUST_{version}_x64-setup.exe"))
    )
}

fn client(body: String) -> GitHubReleaseClient {
    GitHubReleaseClient::new(
        Arc::new(Releases(body)),
        "tbavard",
        "RatioMaster.RUST",
        None,
        UpdatePlatform::WindowsNsis,
    )
}

#[tokio::test]
async fn a_skipped_version_is_silent_at_startup_but_offered_on_request() {
    let current: SemanticVersion = "1.0.0".parse().unwrap();
    let client = client(release_list("v1.1.0", false));
    assert!(matches!(
        check_for_update(&client, &current, false, "1.1.0", false).await,
        UpdateOutcome::Skipped(_)
    ));
    let asked = check_for_update(&client, &current, false, "1.1.0", true).await;
    assert_eq!(asked.message(&current), "Version 1.1.0 is available.");
    assert!(matches!(
        check_for_update(&client, &current, false, "1.0.5", false).await,
        UpdateOutcome::Available(_)
    ));
}

#[tokio::test]
async fn pre_releases_are_offered_only_when_allowed() {
    let current: SemanticVersion = "1.0.0".parse().unwrap();
    let client = client(release_list("v1.1.0-beta.1", true));
    let outcome = check_for_update(&client, &current, false, "", false).await;
    assert_eq!(outcome.message(&current), "You have the latest version (1.0.0).");
    assert!(matches!(
        check_for_update(&client, &current, true, "", false).await,
        UpdateOutcome::Available(_)
    ));
}
