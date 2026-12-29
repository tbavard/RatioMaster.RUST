#[path = "support/raw_http_server.rs"]
mod raw_http_server;

use std::io::Write;
use std::time::Duration;

use ratiomaster_core::clients::ClientProfile;
use ratiomaster_core::net::ProxySettings;
use ratiomaster_core::tracker::TrackerClient;
use ratiomaster_core::tracker::http::{HttpTrackerClient, build_request, host_header, request_target};
use ratiomaster_core::tracker_url::TrackerUrl;
use raw_http_server::{RawHttpServer, answer, latin1, ok};
use rstest::rstest;

fn profile() -> ClientProfile {
    ClientProfile {
        name: "Test 1.0".into(),
        http_protocol: "HTTP/1.1".into(),
        headers: "User-Agent: Test/1.0\r\nHost: {host}\r\nAccept-Encoding: gzip\r\n".into(),
        ..ClientProfile::default()
    }
}

fn client() -> HttpTrackerClient {
    HttpTrackerClient::new(ProxySettings::default(), false).with_timeout(Duration::from_secs(10))
}

async fn ask(url: &str) -> Result<ratiomaster_core::bencode::BDict, String> {
    client()
        .request(&TrackerUrl::parse(url).unwrap(), &profile())
        .await
        .map_err(|e| e.0)
}

fn gzip(data: &[u8]) -> Vec<u8> {
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(data).unwrap();
    encoder.finish().unwrap()
}

#[tokio::test]
async fn sends_exactly_the_profile_request_and_decodes_the_reply() {
    let server = RawHttpServer::start(|_| ok(b"d8:intervali900ee", "")).await;
    let reply = ask(&server.url("/announce?x=1")).await.unwrap();
    assert_eq!(reply.get_int("interval"), Some(900));
    assert_eq!(
        server.requests(),
        [format!(
            "GET /announce?x=1 HTTP/1.1\r\nUser-Agent: Test/1.0\r\nHost: 127.0.0.1:{}\r\nAccept-Encoding: gzip\r\n\r\n",
            server.port
        )]
    );
}

#[tokio::test]
async fn keeps_the_escaping_of_the_url_untouched() {
    let server = RawHttpServer::start(|_| ok(b"d8:intervali900ee", "")).await;
    ask(&server.url("/a%2Db/announce?info_hash=%2D%2E%5F%7E%21&pass=x%2Fy"))
        .await
        .unwrap();
    assert!(server.requests()[0].starts_with("GET /a%2Db/announce?info_hash=%2D%2E%5F%7E%21&pass=x%2Fy HTTP/1.1\r\n"));
}

#[test]
fn host_carries_the_port_unless_the_client_writes_the_bare_host() {
    let url = TrackerUrl::parse("http://t.example:2710/announce").unwrap();
    assert_eq!(host_header(&url, true), "t.example:2710");
    assert_eq!(host_header(&url, false), "t.example");
    assert_eq!(
        host_header(&TrackerUrl::parse("http://t.example/announce").unwrap(), true),
        "t.example"
    );
}

#[test]
fn http_1_0_profiles_write_http_1_0() {
    let profile = ClientProfile {
        name: "Old".into(),
        http_protocol: "HTTP/1.0".into(),
        headers: "Host: {host}\r\n".into(),
        ..Default::default()
    };
    let request = build_request(&TrackerUrl::parse("http://t.example/a?b=1#frag").unwrap(), &profile);
    assert_eq!(latin1(&request), "GET /a?b=1 HTTP/1.0\r\nHost: t.example\r\n\r\n");
}

#[rstest]
#[case("http://t.example", "/")]
#[case("http://t.example?a=1", "/?a=1")]
#[case("http://t.example/a b?\u{e9}=1", "/a%20b?%C3%A9=1")]
fn the_request_target_is_always_valid(#[case] url: &str, #[case] expected: &str) {
    assert_eq!(request_target(url), expected);
}

#[tokio::test]
async fn decodes_gzip_replies() {
    let server = RawHttpServer::start(|_| ok(&gzip(b"d8:completei7ee"), "Content-Encoding: gzip")).await;
    assert_eq!(
        ask(&server.url("/announce?x=1")).await.unwrap().get_int("complete"),
        Some(7)
    );
}

#[tokio::test]
async fn decodes_zlib_and_raw_deflate_replies() {
    let mut zlib = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    zlib.write_all(b"d8:completei3ee").unwrap();
    let mut raw = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
    raw.write_all(b"d8:completei3ee").unwrap();
    for body in [zlib.finish().unwrap(), raw.finish().unwrap()] {
        let server = RawHttpServer::start(move |_| ok(&body, "Content-Encoding: deflate")).await;
        assert_eq!(
            ask(&server.url("/announce?x=1")).await.unwrap().get_int("complete"),
            Some(3)
        );
    }
}

#[tokio::test]
async fn unsupported_encodings_are_named() {
    let server = RawHttpServer::start(|_| ok(b"xx", "Content-Encoding: compress")).await;
    assert_eq!(
        ask(&server.url("/a")).await.unwrap_err(),
        "Unsupported content encoding 'compress'."
    );
}

#[tokio::test]
async fn reads_chunked_replies() {
    let server = RawHttpServer::start(|_| {
        answer(
            "HTTP/1.1 200 OK\nTransfer-Encoding: chunked",
            b"5\r\nd8:co\r\nA;ext=1\r\nmpletei2ee\r\n0\r\n\r\n",
        )
    })
    .await;
    assert_eq!(ask(&server.url("/a")).await.unwrap().get_int("complete"), Some(2));
}

#[tokio::test]
async fn reads_until_the_end_when_there_is_no_length() {
    let server = RawHttpServer::start(|_| answer("HTTP/1.0 200 OK", b"d8:completei4ee")).await;
    assert_eq!(ask(&server.url("/a")).await.unwrap().get_int("complete"), Some(4));
}

#[tokio::test]
async fn follows_redirects() {
    let server = RawHttpServer::start(|request| {
        if request.starts_with("GET /moved") {
            ok(b"d8:completei1ee", "")
        } else {
            answer("HTTP/1.1 302 Found\nLocation: /moved?y=2\nContent-Length: 0", b"")
        }
    })
    .await;
    assert_eq!(
        ask(&server.url("/announce?x=1")).await.unwrap().get_int("complete"),
        Some(1)
    );
    assert!(server.requests()[1].starts_with("GET /moved?y=2 "));
}

#[tokio::test]
async fn stops_after_too_many_redirects() {
    let server = RawHttpServer::start(|_| answer("HTTP/1.1 302 Found\nLocation: /again\nContent-Length: 0", b"")).await;
    let error = ask(&server.url("/a")).await.unwrap_err();
    assert!(error.contains("redirected too many times"));
    assert_eq!(server.requests().len(), 6);
}

#[tokio::test]
async fn non_bencode_replies_become_tracker_errors() {
    let server = RawHttpServer::start(|_| ok(b"<html>nope</html>", "")).await;
    assert_eq!(
        ask(&server.url("/a")).await.unwrap_err(),
        "The tracker answered 200 with something RatioMaster cannot read."
    );
}

#[tokio::test]
async fn empty_replies_become_tracker_errors() {
    let server = RawHttpServer::start(|_| answer("HTTP/1.1 503 Busy\nContent-Length: 0", b"")).await;
    assert!(ask(&server.url("/a")).await.unwrap_err().contains("503"));
}

#[tokio::test]
async fn an_oversized_answer_is_refused() {
    let server = RawHttpServer::start(|_| answer("HTTP/1.1 200 OK\nContent-Length: 999999999", b"")).await;
    assert!(ask(&server.url("/a")).await.unwrap_err().contains("too large"));
}

#[tokio::test]
async fn a_compression_bomb_is_refused() {
    let bomb = gzip(&vec![0u8; 40 * 1024 * 1024]);
    let server = RawHttpServer::start(move |_| ok(&bomb, "Content-Encoding: gzip")).await;
    assert!(ask(&server.url("/a")).await.unwrap_err().contains("too large"));
}

#[tokio::test]
async fn a_cut_off_answer_is_reported() {
    let server = RawHttpServer::start(|_| answer("HTTP/1.1 200 OK\nContent-Length: 50", b"d8:co")).await;
    assert!(ask(&server.url("/a")).await.unwrap_err().contains("cut off"));
}

#[tokio::test]
async fn unreachable_hosts_become_tracker_errors() {
    let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = closed.local_addr().unwrap().port();
    drop(closed);
    let error = ask(&format!("http://127.0.0.1:{port}/announce")).await.unwrap_err();
    assert!(error.starts_with("Could not reach the tracker"), "{error}");
    assert!(!error.contains("os error"));
}

#[tokio::test]
async fn a_silent_tracker_times_out() {
    let silent = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = TrackerUrl::parse(&format!("http://127.0.0.1:{}/a", silent.local_addr().unwrap().port())).unwrap();
    let client = HttpTrackerClient::new(ProxySettings::default(), false).with_timeout(Duration::from_millis(300));
    assert_eq!(
        client.request(&url, &profile()).await.unwrap_err().0,
        "The tracker did not answer in time."
    );
}

#[tokio::test]
async fn dropping_the_request_cancels_it() {
    let silent = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = TrackerUrl::parse(&format!("http://127.0.0.1:{}/a", silent.local_addr().unwrap().port())).unwrap();
    let profile = profile();
    let client = client();
    let outcome = tokio::time::timeout(Duration::from_millis(200), client.request(&url, &profile)).await;
    assert!(outcome.is_err());
}
