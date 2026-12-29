use std::net::{IpAddr, Ipv4Addr};

use ratiomaster_core::bencode::{self, BDict};
use ratiomaster_core::clients::{ClientIdentity, ClientProfile};
use ratiomaster_core::tracker::{
    AnnounceEvent, AnnounceParameters, AnnounceResponse, PeerEndpoint, ScrapeResponse, build_announce, build_scrape,
    responses::parse_compact_peers,
};
use ratiomaster_core::tracker_url::TrackerUrl;
use rstest::rstest;

const INFO_HASH: [u8; 6] = [0x00, 0x41, 0xFF, 0x2D, 0x7A, 0x80];

fn profile() -> ClientProfile {
    ClientProfile {
        name: "Test 1.0".into(),
        hash_upper_case: true,
        def_num_want: 50,
        query: "info_hash={infohash}&peer_id={peerid}&port={port}&uploaded={uploaded}&downloaded={downloaded}&left={left}&numwant={numwant}&key={key}&ip={localip}{event}".into(),
        ..ClientProfile::default()
    }
}

fn identity() -> ClientIdentity {
    ClientIdentity {
        peer_id: "-TS0100-abc".into(),
        key: "KEY1".into(),
    }
}

struct Params {
    uploaded: i64,
    downloaded: i64,
    left: i64,
    total: i64,
    num_want: i32,
    event: AnnounceEvent,
    tracker: &'static str,
    tracker_id: Option<Vec<u8>>,
    info_hash: Vec<u8>,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            uploaded: 0,
            downloaded: 0,
            left: 1000,
            total: 1000,
            num_want: 0,
            event: AnnounceEvent::None,
            tracker: "http://t.example/announce",
            tracker_id: None,
            info_hash: INFO_HASH.to_vec(),
        }
    }
}

fn build(profile: &ClientProfile, p: Params) -> String {
    let tracker = TrackerUrl::parse(p.tracker).unwrap();
    let identity = identity();
    let parameters = AnnounceParameters {
        tracker: &tracker,
        info_hash: &p.info_hash,
        identity: &identity,
        port: 51413,
        uploaded: p.uploaded,
        downloaded: p.downloaded,
        left: p.left,
        total_size: p.total,
        num_want: p.num_want,
        event: p.event,
        local_ip: "10.1.2.3",
        tracker_id: p.tracker_id.as_deref(),
    };
    build_announce(profile, &parameters).unwrap().as_str().to_owned()
}

#[test]
fn the_tracker_id_is_sent_back_escaped() {
    let url = build(
        &profile(),
        Params {
            tracker_id: Some(vec![0x61, 0x20, 0xFF]),
            ..Params::default()
        },
    );
    assert!(url.ends_with("&trackerid=a%20%FF"), "{url}");
    assert!(!build(&profile(), Params::default()).contains("trackerid"));
}

#[test]
fn substitutes_every_placeholder() {
    let url = build(
        &profile(),
        Params {
            num_want: 30,
            ..Params::default()
        },
    );
    assert_eq!(
        url,
        "http://t.example/announce?info_hash=%00A%FF%2Dz%80&peer_id=-TS0100-abc&port=51413&uploaded=0&downloaded=0&left=1000&numwant=30&key=KEY1&ip=10.1.2.3"
    );
}

#[test]
fn hash_escapes_follow_the_profile_casing() {
    let lower = ClientProfile {
        name: "x".into(),
        query: "h={infohash}".into(),
        ..ClientProfile::default()
    };
    assert!(build(&lower, Params::default()).ends_with("h=%00A%ff%2dz%80"));
}

#[rstest]
#[case(AnnounceEvent::None, "")]
#[case(AnnounceEvent::Started, "&event=started")]
#[case(AnnounceEvent::Stopped, "&event=stopped")]
#[case(AnnounceEvent::Completed, "&event=completed")]
fn event_fragment_is_appended(#[case] event: AnnounceEvent, #[case] expected: &str) {
    let url = build(
        &profile(),
        Params {
            event,
            ..Params::default()
        },
    );
    assert!(url.ends_with(&format!("&ip=10.1.2.3{expected}")), "{url}");
}

#[test]
fn uploaded_and_downloaded_are_rounded_down_to_client_granularity() {
    let url = build(
        &profile(),
        Params {
            uploaded: 0x4000 * 3 + 5,
            downloaded: 0x4000 * 2 + 3,
            left: 0x4000 * 4,
            total: 0x4000 * 8,
            ..Params::default()
        },
    );
    assert!(url.contains(&format!("uploaded={}&", 0x4000 * 3)));
    assert!(url.contains(&format!("downloaded={}&", 0x4000 * 2)));
    assert!(url.contains(&format!("left={}&", 0x4000 * 4)));
}

#[test]
fn left_stays_zero_once_complete() {
    assert!(
        build(
            &profile(),
            Params {
                downloaded: 1000,
                left: 0,
                ..Params::default()
            }
        )
        .contains("left=0&")
    );
}

#[test]
fn zero_numwant_falls_back_to_the_client_default_except_when_stopping() {
    assert!(build(&profile(), Params::default()).contains("numwant=50&"));
    assert!(
        build(
            &profile(),
            Params {
                event: AnnounceEvent::Stopped,
                ..Params::default()
            }
        )
        .contains("numwant=0&")
    );
}

#[test]
fn the_tracker_address_and_the_escaping_are_kept_as_written() {
    let profile = ClientProfile {
        name: "x".into(),
        query: "info_hash={infohash}".into(),
        unreserved: "-._~".into(),
        ..ClientProfile::default()
    };
    let url = build(
        &profile,
        Params {
            tracker: "http://t.example/a%2Db/announce?pk=x%2Fy",
            info_hash: vec![0x2D, 0x2E, 0x21, 0x7E, 0x80],
            ..Params::default()
        },
    );
    assert_eq!(url, "http://t.example/a%2Db/announce?pk=x%2Fy&info_hash=-.%21~%80");
}

#[test]
fn without_unreserved_characters_every_symbol_is_escaped() {
    let profile = ClientProfile {
        name: "x".into(),
        query: "info_hash={infohash}".into(),
        hash_upper_case: true,
        ..ClientProfile::default()
    };
    let url = build(
        &profile,
        Params {
            info_hash: vec![0x2D, 0x2E, 0x5F, 0x7E],
            ..Params::default()
        },
    );
    assert!(url.ends_with("info_hash=%2D%2E%5F%7E"));
}

#[test]
fn a_partly_complete_torrent_announces_only_what_is_missing() {
    let url = build(
        &profile(),
        Params {
            left: 750,
            total: 1000,
            ..Params::default()
        },
    );
    assert!(url.contains("downloaded=0&left=750&"));
}

#[test]
fn a_stopped_announce_asks_for_no_peers_whatever_the_setting_says() {
    let url = build(
        &profile(),
        Params {
            num_want: 137,
            event: AnnounceEvent::Stopped,
            ..Params::default()
        },
    );
    assert!(url.contains("numwant=0&"));
}

#[test]
fn existing_query_string_on_the_tracker_is_extended() {
    let url = build(
        &profile(),
        Params {
            tracker: "http://t.example/announce?passkey=abc",
            ..Params::default()
        },
    );
    assert!(url.starts_with("http://t.example/announce?passkey=abc&info_hash="));
}

#[test]
fn scrape_url_replaces_announce_with_scrape() {
    let announce = TrackerUrl::parse("http://t.example/x/announce.php?pk=1").unwrap();
    let url = build_scrape(&profile(), &announce, &INFO_HASH).unwrap();
    assert_eq!(
        url.as_str(),
        "http://t.example/x/scrape.php?pk=1&info_hash=%00A%FF%2Dz%80"
    );
}

#[test]
fn scrape_url_is_unavailable_for_other_tracker_paths() {
    for tracker in ["http://t.example/tracker", "http://t.example/ann"] {
        assert!(build_scrape(&profile(), &TrackerUrl::parse(tracker).unwrap(), &INFO_HASH).is_none());
    }
}

fn reply(data: &[u8]) -> BDict {
    bencode::parse_dict(data).unwrap()
}

#[test]
fn compact_peers_use_big_endian_ports() {
    let peers = parse_compact_peers(&[10, 0, 0, 1, 0x1A, 0xE1, 192, 168, 1, 2, 0x00, 0x50], 4);
    let texts: Vec<_> = peers.iter().map(ToString::to_string).collect();
    assert_eq!(texts, ["10.0.0.1:6881", "192.168.1.2:80"]);
}

#[test]
fn compact_parsing_ignores_a_truncated_tail() {
    assert_eq!(parse_compact_peers(&[10, 0, 0, 1, 0x1A, 0xE1, 1, 2, 3], 4).len(), 1);
}

#[test]
fn parses_a_full_compact_reply() {
    let data = [
        b"d8:completei12e10:incompletei3e8:intervali1800e12:min intervali900e5:peers6:".as_slice(),
        &[10, 0, 0, 1, 0x1A, 0xE1],
        b"e",
    ]
    .concat();
    let response = AnnounceResponse::parse(&reply(&data));
    assert!(!response.is_failure());
    assert_eq!(response.seeders, Some(12));
    assert_eq!(response.leechers, Some(3));
    assert_eq!(response.interval, Some(1800));
    assert_eq!(response.min_interval, Some(900));
    assert_eq!(
        response.peers,
        [PeerEndpoint {
            address: IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1)),
            port: 6881
        }]
    );
}

#[test]
fn parses_ipv6_peers() {
    let address: std::net::Ipv6Addr = "2001:db8::1".parse().unwrap();
    let data = [b"d6:peers618:".as_slice(), &address.octets(), &[0x1A, 0xE1], b"e"].concat();
    let response = AnnounceResponse::parse(&reply(&data));
    assert_eq!(response.peers.len(), 1);
    assert_eq!(response.peers[0].to_string(), "[2001:db8::1]:6881");
}

#[test]
fn parses_dictionary_peers() {
    let response = AnnounceResponse::parse(&reply(
        b"d5:peersld2:ip8:10.0.0.24:porti6881eed2:ip8:bad host4:porti1eeee",
    ));
    assert_eq!(response.peers.len(), 1);
    assert_eq!(response.peers[0].to_string(), "10.0.0.2:6881");
}

#[test]
fn reports_failure_reasons() {
    let response = AnnounceResponse::parse(&reply(b"d14:failure reason12:unregisterede"));
    assert!(response.is_failure());
    assert_eq!(response.failure_reason.as_deref(), Some("unregistered"));
    assert!(response.peers.is_empty());
}

#[test]
fn reads_retry_in() {
    let minutes = AnnounceResponse::parse(&reply(b"d14:failure reason1:x8:retry ini3ee"));
    assert_eq!(minutes.retry_in, Some(std::time::Duration::from_secs(180)));
    let never = AnnounceResponse::parse(&reply(b"d14:failure reason1:x8:retry in5:NEVERe"));
    assert!(never.retry_never);
}

#[test]
fn reads_warning_messages() {
    let response = AnnounceResponse::parse(&reply(b"d8:intervali60e15:warning message4:slowe"));
    assert_eq!(response.warning_message.as_deref(), Some("slow"));
}

#[test]
fn missing_fields_are_none() {
    let response = AnnounceResponse::parse(&reply(b"de"));
    assert_eq!(response.interval, None);
    assert_eq!(response.seeders, None);
    assert_eq!(response.leechers, None);
}

#[test]
fn reads_the_tracker_id() {
    let response = AnnounceResponse::parse(&reply(b"d10:tracker id5:abc 1e"));
    assert_eq!(response.tracker_id.as_deref(), Some(b"abc 1".as_slice()));
}

#[test]
fn scrape_finds_the_entry_by_binary_info_hash() {
    let hash: Vec<u8> = (200..220).collect();
    let data = [
        b"d5:filesd20:".as_slice(),
        &hash,
        b"d8:completei5e10:downloadedi9e10:incompletei2eeee",
    ]
    .concat();
    assert_eq!(
        ScrapeResponse::parse(&reply(&data), &hash).unwrap(),
        ScrapeResponse {
            seeders: 5,
            leechers: 2,
            downloaded: 9
        }
    );
}

#[test]
fn scrape_without_the_torrent_fails() {
    assert!(ScrapeResponse::parse(&reply(b"d5:filesdee"), &[0; 20]).is_err());
}

#[test]
fn scrape_failure_reason_is_raised() {
    let error = ScrapeResponse::parse(&reply(b"d14:failure reason4:nopee"), &[0; 20]).unwrap_err();
    assert_eq!(error.0, "nope");
}
