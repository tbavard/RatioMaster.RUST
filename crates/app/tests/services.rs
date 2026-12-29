use std::path::{Path, PathBuf};
use std::sync::Arc;

use ratiomaster_app::catalog_loader;
use ratiomaster_app::crash_log;
use ratiomaster_app::files;
use ratiomaster_app::import;
use ratiomaster_app::library::{TorrentEntry, TorrentLibrary, check_peer_id, to_int};
use ratiomaster_app::log::{LogStore, PALETTE_SIZE};
use ratiomaster_app::secrets::MemorySecret;
use ratiomaster_app::session_factory::SessionFactory;
use ratiomaster_app::settings::{self, AppSettings, Loaded, ProxyKind, SettingsStore, Theme};
use ratiomaster_core::clients::{ClientCatalog, DEFAULT_CLIENT_NAME};
use ratiomaster_core::engine::LogLevel;
use ratiomaster_core::net::peer_listener::PeerListenerRegistry;
use rstest::rstest;
use tempfile::TempDir;

fn torrent_bytes(name: &str, length: i64) -> Vec<u8> {
    let mut data =
        format!("d8:announce25:http://t.example/announce4:infod6:lengthi{length}e4:name{}:{name}12:piece lengthi16384e6:pieces20:", name.len())
            .into_bytes();
    data.extend_from_slice(&[0; 20]);
    data.extend_from_slice(b"ee");
    data
}

fn write_torrent(dir: &Path, name: &str) -> PathBuf {
    let path = dir.join("sample.torrent");
    std::fs::write(&path, torrent_bytes(name, 100_000)).unwrap();
    path
}

#[test]
fn default_settings_use_the_latest_qbittorrent_and_the_system_theme() {
    let defaults = AppSettings::default();
    assert_eq!(defaults.client_name, DEFAULT_CLIENT_NAME);
    assert_eq!(defaults.theme, Theme::System);
    assert!(defaults.check_for_updates);
    assert!(!defaults.include_pre_releases);
    assert_eq!(defaults.skipped_update_version, "");
}

#[test]
fn settings_keep_the_field_names_and_enum_texts_of_the_dotnet_version() {
    let settings = AppSettings {
        theme: Theme::Dark,
        proxy_type: ProxyKind::Http,
        ..AppSettings::default()
    };
    let json = serde_json::to_string_pretty(&settings).unwrap();
    assert!(json.contains("\"Theme\": \"Dark\""));
    assert!(json.contains("\"ProxyType\": \"Http\""));
    assert!(json.contains("\"UploadRateKiB\": 200"));
    assert!(!json.contains("ProxyPassword"));
}

#[test]
fn start_with_windows_of_older_files_becomes_start_at_login() {
    let mut settings: AppSettings = serde_json::from_str(r#"{"StartWithWindows": true}"#).unwrap();
    settings.normalize();
    assert!(settings.start_at_login);
}

#[test]
fn a_corrupt_settings_file_is_kept_aside() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("settings.json");
    std::fs::write(&path, "{ not json").unwrap();
    match settings::read(&path) {
        Loaded::Unreadable { kept: Some(kept), .. } => {
            assert!(
                kept.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("settings.json.corrupt-")
            );
            assert_eq!(std::fs::read_to_string(kept).unwrap(), "{ not json");
        }
        _ => panic!("the file should be unreadable"),
    }
    assert!(!path.exists());
}

#[test]
fn saved_settings_load_back() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("settings.json");
    let store = SettingsStore::new(path.clone(), AppSettings::default(), LogStore::new());
    store.update(|s| s.interval_seconds = 99_999);
    assert!(store.save());
    let Loaded::File(loaded) = settings::read(&path) else {
        panic!("missing")
    };
    assert_eq!(loaded.interval_seconds, 3600);
}

#[tokio::test]
async fn saves_are_debounced_and_flushed() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("settings.json");
    let store = SettingsStore::new(path.clone(), AppSettings::default(), LogStore::new());
    store.update(|s| s.upload_rate_ki_b = 7);
    store.schedule_save();
    assert!(!path.exists());
    store.flush();
    assert!(std::fs::read_to_string(&path).unwrap().contains("\"UploadRateKiB\": 7"));
}

const WINFORMS: &str = r#"{"Version":"1.0","Client":"BitComet","ClientVersion":"1.20","UploadRate":"120","DownloadRate":"40",
 "Interval":"900","RandomUpload":true,"MinRandUp":"2","MaxRandUp":"20","RandomUploadNext":true,
 "MinRandUpNext":"30","MaxRandUpNext":"90","ScrapeInfo":false,"IgnoreFailureReason":true,"TCPListener":true,
 "ProxyType":"SOCKS5","ProxyHost":"proxy.example","ProxyPort":"1080","ProxyUser":"bob","ProxyPass":"secret123",
 "MinimizeToTray":false,"CloseToTray":true}"#;

#[test]
fn imports_the_settings_of_the_windows_forms_version() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("settings.json");
    std::fs::write(&path, WINFORMS).unwrap();
    let imported = import::import_winforms(&path).unwrap();
    let s = imported.settings;
    assert_eq!(s.client_name, "BitComet 1.20");
    assert_eq!(
        (s.upload_rate_ki_b, s.download_rate_ki_b, s.interval_seconds),
        (120, 40, 900)
    );
    assert!(s.upload_jitter_enabled);
    assert_eq!((s.upload_jitter_min_ki_b, s.upload_jitter_max_ki_b), (2, 20));
    assert!(s.announce_upload_random_enabled);
    assert_eq!(s.announce_upload_min_ki_b, 30);
    assert!(!s.request_scrape);
    assert!(s.ignore_tracker_failure);
    assert!(s.listen_for_peers);
    assert_eq!(s.proxy_type, ProxyKind::Socks5);
    assert_eq!(s.proxy_host, "proxy.example");
    assert_eq!(s.proxy_port, 1080);
    assert_eq!(imported.proxy_password, "secret123");
    assert!(s.close_to_tray);
}

#[rstest]
#[case(r#"{"Version":"none"}"#)]
#[case("[1]")]
#[case("{")]
fn files_the_old_version_never_saved_are_not_imported(#[case] text: &str) {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("settings.json");
    std::fs::write(&path, text).unwrap();
    assert!(import::import_winforms(&path).is_none());
}

#[rstest]
#[case("None", ProxyKind::None)]
#[case("HTTP", ProxyKind::Http)]
#[case("SOCKS4", ProxyKind::Socks4)]
#[case("SOCKS4a", ProxyKind::Socks4a)]
#[case("SOCKS5", ProxyKind::Socks5)]
#[case("telnet", ProxyKind::None)]
fn legacy_proxy_names_are_mapped(#[case] name: &str, #[case] expected: ProxyKind) {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("settings.json");
    std::fs::write(
        &path,
        format!(r#"{{"Version":"1.0","ProxyType":"{name}","Interval":"99999"}}"#),
    )
    .unwrap();
    let imported = import::import_winforms(&path).unwrap();
    assert_eq!(imported.settings.proxy_type, expected);
    assert_eq!(imported.settings.interval_seconds, 3600);
}

#[test]
fn imports_the_data_of_ratiomaster_net_2_without_touching_it() {
    let source = TempDir::new().unwrap();
    let target = TempDir::new().unwrap();
    std::fs::write(
        source.path().join("settings.json"),
        r#"{"Theme":"Light","ClientName":"Deluge 2.2.0","ProxyPassword":"plain"}"#,
    )
    .unwrap();
    let torrent = ratiomaster_core::torrent::TorrentMetadata::parse(&torrent_bytes("Ubuntu", 1000)).unwrap();
    let hash = torrent.info_hash_hex();
    std::fs::create_dir_all(source.path().join("torrents")).unwrap();
    std::fs::write(
        source.path().join("torrents").join(format!("{hash}.torrent")),
        torrent_bytes("Ubuntu", 1000),
    )
    .unwrap();
    std::fs::write(
        source.path().join("torrents.json"),
        format!(r#"[{{"InfoHash":"{hash}","WasRunning":true,"TotalUploaded":5000000000}},{{"InfoHash":"MISSING"}}]"#),
    )
    .unwrap();
    let imported = import::import_dotnet2(source.path(), target.path()).unwrap();
    assert_eq!(imported.settings.theme, Theme::Light);
    assert_eq!(imported.settings.client_name, "Deluge 2.2.0");
    assert_eq!(imported.proxy_password, "plain");
    assert_eq!(imported.torrents, 1);
    let library = TorrentLibrary::new(target.path().to_path_buf(), LogStore::new());
    let loaded = library.load_all();
    assert_eq!(loaded.len(), 1);
    assert!(!loaded[0].entry.was_running);
    assert_eq!(loaded[0].entry.total_uploaded, 5_000_000_000);
    assert!(
        std::fs::read_to_string(source.path().join("torrents.json"))
            .unwrap()
            .contains("\"WasRunning\":true")
    );
}

#[cfg(windows)]
#[test]
fn dpapi_passwords_of_the_dotnet_version_are_decrypted() {
    use base64::Engine;
    let protected = import::dpapi::protect("p@ss w0rd \u{e9}".as_bytes()).unwrap();
    let value = format!("dpapi:{}", base64::engine::general_purpose::STANDARD.encode(protected));
    assert_eq!(import::unprotect(&value), "p@ss w0rd \u{e9}");
    assert_eq!(import::unprotect("dpapi:AAAA"), "");
    assert_eq!(import::unprotect("plain text"), "plain text");
}

#[rstest]
#[case(f64::NAN, 0)]
#[case(f64::INFINITY, 0)]
#[case(-5.0, 0)]
#[case(12.4, 12)]
#[case(12.6, 13)]
#[case(12.5, 12)]
#[case(1e12, i32::MAX)]
fn numbers_from_fields_are_bounded(#[case] value: f64, #[case] expected: i32) {
    assert_eq!(to_int(value, i32::MAX), expected);
}

#[test]
fn entries_are_normalized_before_use() {
    let entry = TorrentEntry {
        stop_kind_index: 99,
        custom_port: 70000,
        initial_percent: f64::NAN,
        ..TorrentEntry::default()
    };
    let normalized = entry.normalized();
    assert_eq!(normalized.stop_kind_index, 7);
    assert_eq!(normalized.custom_port, 65535);
    assert!(normalized.initial_percent.abs() < f64::EPSILON);
}

#[test]
fn an_imported_torrent_is_copied_under_its_upper_case_info_hash() {
    let dir = TempDir::new().unwrap();
    let library = TorrentLibrary::new(dir.path().join("data"), LogStore::new());
    let torrent = library.import(&write_torrent(dir.path(), "Sample.iso")).unwrap();
    let stored = library.stored_path(&torrent.info_hash_hex());
    assert!(stored.exists());
    assert_eq!(torrent.info_hash_hex(), torrent.info_hash_hex().to_uppercase());
    assert_eq!(library.import(Path::new("")).unwrap_err(), "The file path is empty.");
}

#[test]
fn every_entry_field_survives_a_restart_and_missing_files_are_skipped() {
    let dir = TempDir::new().unwrap();
    let library = TorrentLibrary::new(dir.path().join("data"), LogStore::new());
    let torrent = library.import(&write_torrent(dir.path(), "Sample.iso")).unwrap();
    let entry = TorrentEntry {
        info_hash: torrent.info_hash_hex(),
        client_name: "uTorrent 3.6.0".into(),
        upload_rate_ki_b: 300,
        download_rate_ki_b: 20,
        initial_percent: 42.5,
        stop_kind_index: 7,
        stop_value: 2.0,
        custom_peer_id: "-UT3600-abcdefghijkl".into(),
        custom_key: "ABCDEF01".into(),
        custom_port: 51413,
        custom_num_want: 80,
        total_uploaded: 5_000_000_000,
        total_downloaded: 12,
        was_running: true,
    };
    let missing = TorrentEntry {
        info_hash: "00".repeat(20),
        ..TorrentEntry::default()
    };
    library.save(&[entry.clone(), missing]);
    let loaded = library.load_all();
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0].entry, entry);
}

#[test]
fn a_corrupt_torrent_list_gives_an_empty_list_and_is_kept() {
    let dir = TempDir::new().unwrap();
    std::fs::write(dir.path().join("torrents.json"), "{ nope").unwrap();
    let log = LogStore::new();
    let library = TorrentLibrary::new(dir.path().to_path_buf(), log.clone());
    assert!(library.load_all().is_empty());
    assert!(
        log.entries()[0]
            .message
            .contains("The unreadable file was kept as torrents.json.corrupt-")
    );
    library.save(&[]);
    assert_eq!(std::fs::read_to_string(dir.path().join("torrents.json")).unwrap(), "[]");
}

#[rstest]
#[case("", None)]
#[case("-UT3600-%00%01abcdefghij", None)]
#[case("-qB5240-abcdefghijkl", None)]
#[case("-qB5240-short", Some(13))]
#[case("-qB5240-abcdefghijklmnop", Some(24))]
#[case("-qB5240-abcdefghijk%zz", Some(22))]
fn custom_peer_ids_must_be_twenty_bytes(#[case] peer_id: &str, #[case] length: Option<usize>) {
    let expected = length.map(|n| format!("The peer ID must be 20 bytes; this one is {n}. Escape bytes as %xx."));
    assert_eq!(check_peer_id(peer_id), expected);
}

#[test]
fn log_lines_have_labels_colors_and_a_copy_format() {
    let log = LogStore::new();
    log.info("started");
    log.add(LogLevel::Warning, Some("Ubuntu".into()), "Announce failed".into());
    log.add(LogLevel::Debug, None, "hidden".into());
    let entries = log.entries();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].source_label(), "Application");
    assert!(entries[0].line().ends_with(" INFO  [Application] started"));
    assert!(entries[1].line().ends_with(" WARN  [Ubuntu] Announce failed"));
    assert_eq!(entries[1].view().time.len(), 8);
    assert!(entries[1].is_problem());
}

#[test]
fn every_torrent_gets_the_next_color_and_the_application_takes_none() {
    let log = LogStore::new();
    log.info("app");
    let colors: Vec<usize> = (0..PALETTE_SIZE + 1)
        .map(|i| {
            log.add(LogLevel::Information, Some(format!("t{i}")), "x".into());
            log.entries().last().unwrap().color_index
        })
        .collect();
    assert_eq!(colors, [0, 1, 2, 3, 4, 5, 6, 7, 0]);
    assert_eq!(log.entries()[0].color_index, 0);
}

#[test]
fn the_log_keeps_two_thousand_lines() {
    let log = LogStore::new();
    for i in 0..2100 {
        log.info(format!("line {i}"));
    }
    let entries = log.entries();
    assert_eq!(entries.len(), 2000);
    assert_eq!(entries[0].message, "line 100");
}

#[test]
fn a_user_clients_file_replaces_the_built_in_catalog_or_falls_back() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("clients.json");
    let log = LogStore::new();
    assert_eq!(catalog_loader::load(&path, &log).profiles().len(), 25);
    std::fs::write(&path, r#"[{"Name":"Mine 1.0","Query":"a={infohash}"}]"#).unwrap();
    assert_eq!(catalog_loader::load(&path, &log).profiles().len(), 1);
    for broken in ["{ not json", "[]", r#"[{"Query":"missing name"}]"#] {
        std::fs::write(&path, broken).unwrap();
        assert_eq!(catalog_loader::load(&path, &log).profiles().len(), 25);
    }
    assert!(log.entries().iter().any(|e| e.message.starts_with("Ignoring ")));
}

#[test]
fn the_user_clients_file_is_created_once() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("clients.json");
    catalog_loader::ensure_user_file(&path).unwrap();
    std::fs::write(&path, "mine").unwrap();
    catalog_loader::ensure_user_file(&path).unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "mine");
}

#[test]
fn a_large_crash_log_starts_again() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("crash.log");
    std::fs::write(&path, vec![b'x'; 600 * 1024]).unwrap();
    crash_log::write_to(&path, "ui", "boom");
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.len() < 100 * 1024);
    assert!(text.contains("[ui] boom"));
}

#[test]
fn atomic_writes_leave_no_temporary_file() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("a").join("b.json");
    files::write_atomic(&path, b"[]").unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), b"[]");
    assert!(!dir.path().join("a").join("b.json.tmp").exists());
}

fn factory(dir: &Path, settings: AppSettings) -> SessionFactory {
    SessionFactory {
        settings: SettingsStore::new(dir.join("settings.json"), settings, LogStore::new()),
        catalog: Arc::new(ClientCatalog::load_default()),
        secret: Arc::new(MemorySecret::default()),
        log: LogStore::new(),
        listeners: PeerListenerRegistry::new(),
    }
}

#[test]
fn each_client_draws_one_port_from_its_range_and_keeps_it() {
    let dir = TempDir::new().unwrap();
    let factory = factory(dir.path(), AppSettings::default());
    let catalog = ClientCatalog::load_default();
    let utorrent = catalog.get("uTorrent 3.6.0").unwrap();
    let port = factory.port_for(utorrent);
    assert!((10000..=64999).contains(&port));
    assert_eq!(factory.port_for(utorrent), port);
    assert_eq!(factory.settings.get().client_ports["uTorrent 3.6.0"], i32::from(port));
    let vuze = catalog.get("Vuze 5.7.6.0").unwrap();
    for _ in 0..50 {
        factory.settings.update(|s| s.client_ports.clear());
        let port = factory.port_for(vuze);
        assert!(!(45100..=45110).contains(&port));
    }
}

#[test]
fn a_saved_port_outside_the_range_is_drawn_again() {
    let dir = TempDir::new().unwrap();
    let mut settings = AppSettings::default();
    settings.client_ports.insert("uTorrent 3.6.0".into(), 2000);
    let factory = factory(dir.path(), settings);
    let catalog = ClientCatalog::load_default();
    assert_ne!(factory.port_for(catalog.get("uTorrent 3.6.0").unwrap()), 2000);
}

#[tokio::test]
async fn a_custom_port_wins_and_is_not_saved() {
    let dir = TempDir::new().unwrap();
    let factory = factory(dir.path(), AppSettings::default());
    let torrent = Arc::new(ratiomaster_core::torrent::TorrentMetadata::parse(&torrent_bytes("a", 1000)).unwrap());
    let entry = TorrentEntry {
        client_name: "uTorrent 3.6.0".into(),
        custom_port: 6881,
        ..TorrentEntry::default()
    };
    let session = factory.create(&torrent, &entry).unwrap();
    assert_eq!(session.snapshot().port, 6881);
    assert!(factory.settings.get().client_ports.is_empty());
}

#[tokio::test]
async fn a_bad_custom_peer_id_refuses_the_start() {
    let dir = TempDir::new().unwrap();
    let factory = factory(dir.path(), AppSettings::default());
    let torrent = Arc::new(ratiomaster_core::torrent::TorrentMetadata::parse(&torrent_bytes("a", 1000)).unwrap());
    let entry = TorrentEntry {
        custom_peer_id: "short".into(),
        ..TorrentEntry::default()
    };
    let Err(message) = factory.create(&torrent, &entry) else {
        panic!("the start should be refused")
    };
    assert!(message.starts_with("The peer ID must be 20 bytes"));
}
