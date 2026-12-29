use rand::SeedableRng;
use rand::rngs::StdRng;
use ratiomaster_core::clients::{ClientCatalog, ClientIdentity, DEFAULT_CLIENT_NAME};
use ratiomaster_core::percent;
use ratiomaster_core::tracker::{AnnounceEvent, AnnounceParameters, build_announce};
use ratiomaster_core::tracker_url::TrackerUrl;
use regex::Regex;
use rstest::rstest;
use sha1::{Digest, Sha1};

const BASE36: &str = "0123456789abcdefghijklmnopqrstuvwxyz";

fn catalog() -> ClientCatalog {
    ClientCatalog::load_default()
}

fn identity(catalog: &ClientCatalog, client: &str, seed: u64) -> ClientIdentity {
    ClientIdentity::generate(catalog.get_or_default(client), &mut StdRng::seed_from_u64(seed)).unwrap()
}

fn announce(
    catalog: &ClientCatalog,
    client: &str,
    identity: &ClientIdentity,
    event: AnnounceEvent,
    left: i64,
) -> String {
    let tracker = TrackerUrl::parse("http://t.example:2710/announce").unwrap();
    let info_hash: Vec<u8> = (0..20u8).map(|i| i.wrapping_mul(13)).collect();
    let parameters = AnnounceParameters {
        tracker: &tracker,
        info_hash: &info_hash,
        identity,
        port: 51413,
        uploaded: 0,
        downloaded: 0,
        left,
        total_size: 1000,
        num_want: 0,
        event,
        local_ip: "10.1.2.3",
        tracker_id: None,
    };
    build_announce(catalog.get_or_default(client), &parameters)
        .unwrap()
        .as_str()
        .to_owned()
}

#[test]
fn every_profile_builds_a_twenty_byte_peer_id_and_a_clean_request() {
    let catalog = catalog();
    for profile in catalog.profiles() {
        for seed in 0..50 {
            let identity = ClientIdentity::generate(profile, &mut StdRng::seed_from_u64(seed)).unwrap();
            assert_eq!(percent::decode(&identity.peer_id).len(), 20, "{}", profile.name);
            assert!(!identity.key.is_empty());
            let url = announce(&catalog, &profile.name, &identity, AnnounceEvent::None, 500);
            assert!(
                !url.chars().any(|c| matches!(c, '\\' | ' ' | '#') || c > '\x7e'),
                "{url}"
            );
        }
        assert!(profile.headers.contains("Host: {host}"));
    }
}

#[rstest]
#[case("Transmission 3.00", "-TR3000-")]
#[case("Transmission 2.94", "-TR2940-")]
fn transmission_peer_ids_carry_its_check_character(#[case] client: &str, #[case] prefix: &str) {
    let catalog = catalog();
    let key_pattern = Regex::new("^[0-9a-f]{1,8}$").unwrap();
    for seed in 0..100 {
        let identity = identity(&catalog, client, seed);
        let suffix = identity.peer_id.strip_prefix(prefix).unwrap();
        assert_eq!(suffix.len(), 12);
        let sum: usize = suffix.chars().map(|c| BASE36.find(c).unwrap()).sum();
        assert_eq!(sum % 36, 0);
        assert!(key_pattern.is_match(&identity.key));
        assert!(i64::from_str_radix(&identity.key, 16).unwrap() <= i64::from(i32::MAX));
    }
}

#[rstest]
#[case("uTorrent 3.6.0")]
#[case("BitTorrent 7.11.0 (47255)")]
fn utorrent_peer_ids_end_with_the_sha1_of_what_comes_before(#[case] client: &str) {
    let catalog = catalog();
    for seed in 0..100 {
        let bytes = percent::decode(&identity(&catalog, client, seed).peer_id);
        assert_eq!(Sha1::digest(&bytes[..18])[..2], bytes[18..]);
        assert!(!bytes[10..18].contains(&0));
    }
}

#[rstest]
#[case("qBittorrent 5.3.1", "-qB5310-")]
#[case("qBittorrent 5.2.4", "-qB5240-")]
#[case("Deluge 2.1.1", "-DE211s-")]
fn libtorrent_peer_ids_use_only_characters_that_need_no_escaping(#[case] client: &str, #[case] prefix: &str) {
    const URL_SAFE: &str = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz-_.!~*()";
    let catalog = catalog();
    for seed in 0..100 {
        let peer_id = identity(&catalog, client, seed).peer_id;
        assert!(
            peer_id
                .strip_prefix(prefix)
                .unwrap()
                .chars()
                .all(|c| URL_SAFE.contains(c))
        );
    }
}

#[test]
fn random_peer_id_bytes_are_never_zero() {
    let catalog = catalog();
    for seed in 0..200 {
        assert!(!percent::decode(&identity(&catalog, "BitComet 1.20", seed).peer_id)[8..].contains(&0));
    }
}

#[test]
fn a_seeding_vuze_asks_for_fewer_peers() {
    let catalog = catalog();
    let identity = identity(&catalog, "Vuze 5.7.6.0", 1);
    assert!(announce(&catalog, "Vuze 5.7.6.0", &identity, AnnounceEvent::None, 500).contains("numwant=75&"));
    assert!(announce(&catalog, "Vuze 5.7.6.0", &identity, AnnounceEvent::None, 0).contains("numwant=37&"));
}

#[test]
fn bitcomet_2_keeps_its_numwant_and_its_local_address_on_every_announce() {
    let catalog = catalog();
    let identity = identity(&catalog, "BitComet 2.22", 1);
    assert!(!announce(&catalog, "BitComet 2.22", &identity, AnnounceEvent::Stopped, 500).contains("numwant=0&"));
    assert!(announce(&catalog, "BitComet 2.22", &identity, AnnounceEvent::Started, 500).contains("localip=10.1.2.3"));
}

#[test]
fn older_bitcomet_leaves_its_local_address_out_of_the_started_announce() {
    let catalog = catalog();
    let identity = identity(&catalog, "BitComet 1.20", 1);
    assert!(!announce(&catalog, "BitComet 1.20", &identity, AnnounceEvent::Started, 500).contains("localip"));
    assert!(
        announce(&catalog, "BitComet 1.20", &identity, AnnounceEvent::None, 500)
            .contains("&natmapped=1&localip=10.1.2.3")
    );
    assert!(announce(&catalog, "BitComet 1.20", &identity, AnnounceEvent::Stopped, 500).contains("numwant=0&"));
}

#[test]
fn bitcomet_writes_the_bare_host() {
    let catalog = catalog();
    assert!(!catalog.get_or_default("BitComet 1.20").host_port);
    assert!(catalog.get_or_default("qBittorrent 5.2.4").host_port);
}

#[test]
fn the_default_client_is_the_latest_qbittorrent() {
    let catalog = catalog();
    let families: Vec<_> = catalog.families().iter().filter(|f| f.name == "qBittorrent").collect();
    assert_eq!(families.len(), 1);
    assert_eq!(catalog.versions(families[0]).next().unwrap().name, DEFAULT_CLIENT_NAME);
}

#[test]
fn each_family_lists_its_latest_version_first() {
    let catalog = catalog();
    for family in catalog.families() {
        let versions: Vec<Vec<u32>> = catalog
            .versions(family)
            .map(|profile| {
                let first = profile.display_version().split(' ').next().unwrap_or("");
                let cleaned: String = first.chars().filter(|c| c.is_ascii_digit() || *c == '.').collect();
                cleaned.split('.').map(|part| part.parse().unwrap()).collect()
            })
            .collect();
        let mut sorted = versions.clone();
        sorted.sort_by(|a, b| b.cmp(a));
        assert_eq!(versions, sorted, "{}", family.name);
    }
}

#[rstest]
#[case("uTorrent 3.5.5", "uTorrent 3.6.0")]
#[case("uTorrent 3.2.0", "uTorrent 3.6.0")]
#[case("qBittorrent 5.0.3", "qBittorrent 5.3.1")]
#[case("rTorrent 0.16.20", "rTorrent 0.16.30")]
#[case("TRANSMISSION 2.92 (14714)", "Transmission 3.00")]
#[case("Azureus 3.1.1.0", DEFAULT_CLIENT_NAME)]
#[case("uTorrentX 1.0", DEFAULT_CLIENT_NAME)]
#[case("", DEFAULT_CLIENT_NAME)]
fn a_removed_version_moves_to_the_latest_version_of_the_same_client(#[case] removed: &str, #[case] expected: &str) {
    assert_eq!(catalog().get_or_default(removed).name, expected);
}
