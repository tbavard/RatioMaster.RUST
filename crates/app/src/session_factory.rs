//! Builds a session from the settings and the options of a torrent.

use std::net::UdpSocket;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use rand::SeedableRng;
use rand::rngs::StdRng;
use ratiomaster_core::clients::{ClientCatalog, ClientIdentity, ClientProfile, identity, ports};
use ratiomaster_core::engine::{
    RateJitter, RatioSession, SessionParts, SessionSettings, StopCondition, StopKind, SystemClock,
};
use ratiomaster_core::net::peer_listener::PeerListenerRegistry;
use ratiomaster_core::torrent::TorrentMetadata;
use ratiomaster_core::tracker::http::HttpTrackerClient;
use ratiomaster_core::tracker::udp::UdpTrackerClient;
use ratiomaster_core::tracker::{DispatchingTrackerClient, NoUdpThroughProxy, TrackerClient};

use crate::library::{TorrentEntry, check_peer_id};
use crate::log::LogStore;
use crate::secrets::SecretStore;
use crate::settings::SettingsStore;

/// The address of the interface that reaches the Internet: a UDP "connect" sends nothing.
static LOCAL_IP: LazyLock<String> = LazyLock::new(|| {
    UdpSocket::bind("0.0.0.0:0")
        .and_then(|socket| {
            socket.connect("192.0.2.1:9")?;
            socket.local_addr()
        })
        .map(|address| address.ip().to_string())
        .unwrap_or_else(|_| "127.0.0.1".into())
});

pub struct SessionFactory {
    pub settings: Arc<SettingsStore>,
    pub catalog: Arc<ClientCatalog>,
    pub secret: Arc<dyn SecretStore>,
    pub log: LogStore,
    pub listeners: PeerListenerRegistry,
}

impl SessionFactory {
    /// The listening port of a client: drawn once from its ranges, kept in the settings and reused.
    pub fn port_for(&self, profile: &ClientProfile) -> u16 {
        let saved = self.settings.get().client_ports.get(&profile.name).copied();
        if let Some(port) = saved.filter(|&p| ports::contains(&profile.port_ranges, i64::from(p))) {
            return u16::try_from(port).unwrap_or(0);
        }
        let port = ports::pick(&profile.port_ranges, &mut rand::rng());
        self.settings
            .update(|s| s.client_ports.insert(profile.name.clone(), i32::from(port)));
        self.settings.save();
        port
    }

    pub fn create(&self, torrent: &Arc<TorrentMetadata>, options: &TorrentEntry) -> Result<Arc<RatioSession>, String> {
        let s = self.settings.get();
        let profile = self.catalog.get_or_default(&options.client_name).clone();
        let proxy = s.proxy(Some(self.secret.get()).filter(|p| !p.is_empty()));
        let udp: Box<dyn TrackerClient> = if proxy.is_enabled() {
            Box::new(NoUdpThroughProxy)
        } else {
            Box::new(UdpTrackerClient::default())
        };
        let tracker = DispatchingTrackerClient {
            http: HttpTrackerClient::new(proxy.clone(), s.accept_invalid_certificates),
            udp,
        };
        if let Some(problem) = check_peer_id(&options.custom_peer_id) {
            return Err(problem);
        }
        let mut random = StdRng::from_rng(&mut rand::rng());
        let peer_id = match options.custom_peer_id.trim() {
            "" => identity::expand(&profile.peer_id_template, &mut random, &profile.unreserved)
                .map_err(|e| e.to_string())?,
            custom => custom.to_owned(),
        };
        let key = match options.custom_key.trim() {
            "" => {
                identity::expand(&profile.key_template, &mut random, &profile.unreserved).map_err(|e| e.to_string())?
            }
            custom => custom.to_owned(),
        };
        let key_refresh = (options.custom_key.trim().is_empty() && profile.key_refresh_minutes > 0)
            .then(|| Duration::from_secs(u64::try_from(profile.key_refresh_minutes).unwrap_or(0) * 60));
        let port = if options.custom_port > 0 {
            u16::try_from(options.custom_port).unwrap_or(0)
        } else {
            self.port_for(&profile)
        };
        let jitter = |enabled: bool, min: i32, max: i32| enabled.then(|| RateJitter::new(min, max));
        let settings = SessionSettings {
            port: i32::from(port),
            num_want: options.custom_num_want,
            key_refresh,
            upload_rate: i64::from(options.upload_rate_ki_b) * 1024,
            download_rate: i64::from(options.download_rate_ki_b) * 1024,
            initial_percent_complete: options.initial_percent,
            interval: s.interval_seconds,
            upload_jitter: jitter(
                s.upload_jitter_enabled,
                s.upload_jitter_min_ki_b,
                s.upload_jitter_max_ki_b,
            ),
            download_jitter: jitter(
                s.download_jitter_enabled,
                s.download_jitter_min_ki_b,
                s.download_jitter_max_ki_b,
            ),
            randomize_upload_on_announce: jitter(
                s.announce_upload_random_enabled,
                s.announce_upload_min_ki_b,
                s.announce_upload_max_ki_b,
            ),
            randomize_download_on_announce: jitter(
                s.announce_download_random_enabled,
                s.announce_download_min_ki_b,
                s.announce_download_max_ki_b,
            ),
            request_scrape: s.request_scrape,
            pause_upload_without_leechers: s.pause_upload_without_leechers,
            ignore_tracker_failure: s.ignore_tracker_failure,
            listen_for_peers: s.listen_for_peers && !proxy.is_enabled(),
            stop_condition: StopCondition {
                kind: StopKind::from_index(options.stop_kind_index),
                value: options.stop_value,
            },
            prior_uploaded: options.total_uploaded,
            prior_downloaded: options.total_downloaded,
            local_ip: LOCAL_IP.clone(),
        };
        Ok(RatioSession::new(SessionParts {
            torrent: torrent.clone(),
            profile,
            identity: ClientIdentity { peer_id, key },
            settings,
            tracker: Arc::new(tracker),
            clock: Arc::new(SystemClock::default()),
            random,
            log: self.log.torrent_sink(&torrent.name),
            listeners: self.listeners.clone(),
        }))
    }
}
