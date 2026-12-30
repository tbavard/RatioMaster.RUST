//! The settings page and AppSettings, in both directions.

use ratiomaster_app::settings::{AppSettings, ProxyKind, Theme};

use crate::SettingsData;
use crate::ui::Families;

const THEMES: [Theme; 3] = [Theme::System, Theme::Light, Theme::Dark];
const PROXIES: [ProxyKind; 5] = [
    ProxyKind::None,
    ProxyKind::Http,
    ProxyKind::Socks4,
    ProxyKind::Socks4a,
    ProxyKind::Socks5,
];

fn index_of<T: PartialEq>(list: &[T], value: &T) -> i32 {
    list.iter()
        .position(|v| v == value)
        .and_then(|i| i32::try_from(i).ok())
        .unwrap_or(0)
}

fn pick<T: Copy>(list: &[T], index: i32) -> T {
    usize::try_from(index)
        .ok()
        .and_then(|i| list.get(i))
        .copied()
        .unwrap_or(list[0])
}

#[allow(clippy::cast_precision_loss)]
fn real(value: i32) -> f32 {
    value as f32
}

#[allow(clippy::cast_possible_truncation)]
fn whole(value: f32) -> i32 {
    value.round() as i32
}

#[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
pub fn data_of(s: &AppSettings, families: &Families) -> SettingsData {
    let (family, version) = families.resolve(&s.client_name);
    SettingsData {
        theme: index_of(&THEMES, &s.theme),
        minimize_to_tray: s.minimize_to_tray,
        close_to_tray: s.close_to_tray,
        start_at_login: s.start_at_login,
        resume_torrents: s.resume_torrents_on_start,
        show_notifications: s.show_notifications,
        client_family: family as i32,
        client_version: version as i32,
        upload: real(s.upload_rate_ki_b),
        download: real(s.download_rate_ki_b),
        interval: real(s.interval_seconds),
        upload_jitter: s.upload_jitter_enabled,
        upload_jitter_min: real(s.upload_jitter_min_ki_b),
        upload_jitter_max: real(s.upload_jitter_max_ki_b),
        download_jitter: s.download_jitter_enabled,
        download_jitter_min: real(s.download_jitter_min_ki_b),
        download_jitter_max: real(s.download_jitter_max_ki_b),
        announce_upload: s.announce_upload_random_enabled,
        announce_upload_min: real(s.announce_upload_min_ki_b),
        announce_upload_max: real(s.announce_upload_max_ki_b),
        announce_download: s.announce_download_random_enabled,
        announce_download_min: real(s.announce_download_min_ki_b),
        announce_download_max: real(s.announce_download_max_ki_b),
        scrape: s.request_scrape,
        pause_without_leechers: s.pause_upload_without_leechers,
        ignore_failure: s.ignore_tracker_failure,
        accept_invalid_certificates: s.accept_invalid_certificates,
        listen_for_peers: s.listen_for_peers,
        proxy_type: index_of(&PROXIES, &s.proxy_type),
        proxy_host: s.proxy_host.as_str().into(),
        proxy_port: real(s.proxy_port),
        proxy_user: s.proxy_user.as_str().into(),
        check_for_updates: s.check_for_updates,
        include_pre_releases: s.include_pre_releases,
    }
}

/// The settings with what the page shows; what the page does not show is kept.
pub fn apply(d: &SettingsData, current: &AppSettings, families: &Families) -> AppSettings {
    AppSettings {
        theme: pick(&THEMES, d.theme),
        minimize_to_tray: d.minimize_to_tray,
        close_to_tray: d.close_to_tray,
        client_name: families
            .name(d.client_family, d.client_version)
            .unwrap_or_else(|| current.client_name.clone()),
        upload_rate_ki_b: whole(d.upload),
        download_rate_ki_b: whole(d.download),
        interval_seconds: whole(d.interval),
        upload_jitter_enabled: d.upload_jitter,
        upload_jitter_min_ki_b: whole(d.upload_jitter_min),
        upload_jitter_max_ki_b: whole(d.upload_jitter_max),
        download_jitter_enabled: d.download_jitter,
        download_jitter_min_ki_b: whole(d.download_jitter_min),
        download_jitter_max_ki_b: whole(d.download_jitter_max),
        announce_upload_random_enabled: d.announce_upload,
        announce_upload_min_ki_b: whole(d.announce_upload_min),
        announce_upload_max_ki_b: whole(d.announce_upload_max),
        announce_download_random_enabled: d.announce_download,
        announce_download_min_ki_b: whole(d.announce_download_min),
        announce_download_max_ki_b: whole(d.announce_download_max),
        request_scrape: d.scrape,
        pause_upload_without_leechers: d.pause_without_leechers,
        ignore_tracker_failure: d.ignore_failure,
        accept_invalid_certificates: d.accept_invalid_certificates,
        listen_for_peers: d.listen_for_peers,
        check_for_updates: d.check_for_updates,
        resume_torrents_on_start: d.resume_torrents,
        start_at_login: d.start_at_login,
        show_notifications: d.show_notifications,
        include_pre_releases: d.include_pre_releases,
        proxy_type: pick(&PROXIES, d.proxy_type),
        proxy_host: d.proxy_host.to_string(),
        proxy_port: whole(d.proxy_port),
        proxy_user: d.proxy_user.to_string(),
        ..current.clone()
    }
}
