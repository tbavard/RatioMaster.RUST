use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ratiomaster_core::bencode::BDict;
use ratiomaster_core::clients::ClientProfile;
use ratiomaster_core::tracker::udp::UdpTrackerClient;
use ratiomaster_core::tracker::{
    AnnounceResponse, DispatchingTrackerClient, ScrapeResponse, TrackerClient, TrackerError, TrackerFuture,
};
use ratiomaster_core::tracker_url::TrackerUrl;
use tokio::net::UdpSocket;

const INFO_HASH_QUERY: &str = "info_hash=%01%02%03%04%05%06%07%08%09%0a%0b%0c%0d%0e%0f%10%11%12%13%14";

type Answer = dyn Fn(&[u8]) -> Option<Vec<u8>> + Send + Sync;

struct FakeUdpTracker {
    port: u16,
    received: Arc<Mutex<Vec<Vec<u8>>>>,
    task: tokio::task::JoinHandle<()>,
}

impl FakeUdpTracker {
    async fn start(answer: impl Fn(&[u8]) -> Option<Vec<u8>> + Send + Sync + 'static) -> Self {
        let socket = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let port = socket.local_addr().unwrap().port();
        let received = Arc::new(Mutex::new(Vec::new()));
        let log = received.clone();
        let answer: Arc<Answer> = Arc::new(answer);
        let task = tokio::spawn(async move {
            let mut buffer = [0u8; 2048];
            while let Ok((length, from)) = socket.recv_from(&mut buffer).await {
                let packet = buffer[..length].to_vec();
                log.lock().unwrap().push(packet.clone());
                if let Some(reply) = answer(&packet) {
                    let _ = socket.send_to(&reply, from).await;
                }
            }
        });
        Self { port, received, task }
    }

    fn announce_url(&self) -> TrackerUrl {
        TrackerUrl::parse(&format!(
            "udp://127.0.0.1:{}/announce?{INFO_HASH_QUERY}&peer_id=-qB5030-abcdefghijkl&port=51413&uploaded=100&downloaded=50&left=900&key=0A0B0C0D&numwant=80&event=started",
            self.port
        ))
        .unwrap()
    }
}

impl Drop for FakeUdpTracker {
    fn drop(&mut self) {
        self.task.abort();
    }
}

fn reply(action: i32, request: &[u8], body: &[&[u8]]) -> Vec<u8> {
    let mut data = action.to_be_bytes().to_vec();
    data.extend_from_slice(&request[12..16]);
    for part in body {
        data.extend_from_slice(part);
    }
    data
}

fn serve_protocol(request: &[u8]) -> Option<Vec<u8>> {
    Some(match request.len() {
        16 => reply(0, request, &[&[1, 2, 3, 4, 5, 6, 7, 8]]),
        98 => reply(
            1,
            request,
            &[
                &1800i32.to_be_bytes(),
                &4i32.to_be_bytes(),
                &9i32.to_be_bytes(),
                &[10, 0, 0, 1, 0x1A, 0xE1],
            ],
        ),
        _ => reply(
            2,
            request,
            &[&7i32.to_be_bytes(), &30i32.to_be_bytes(), &2i32.to_be_bytes()],
        ),
    })
}

fn client() -> UdpTrackerClient {
    UdpTrackerClient::with_timeouts(vec![Duration::from_millis(1000), Duration::from_millis(1000)])
}

fn profile() -> ClientProfile {
    ClientProfile {
        name: "x".into(),
        ..ClientProfile::default()
    }
}

#[tokio::test]
async fn announces_and_translates_the_answer_like_an_http_tracker() {
    let tracker = FakeUdpTracker::start(serve_protocol).await;
    let response = AnnounceResponse::parse(&client().request(&tracker.announce_url(), &profile()).await.unwrap());
    assert_eq!(response.interval, Some(1800));
    assert_eq!(response.seeders, Some(9));
    assert_eq!(response.leechers, Some(4));
    assert_eq!(response.peers.len(), 1);
    assert_eq!(response.peers[0].to_string(), "10.0.0.1:6881");
}

#[tokio::test]
async fn sends_the_values_of_the_announce_in_the_binary_request() {
    let tracker = FakeUdpTracker::start(serve_protocol).await;
    client().request(&tracker.announce_url(), &profile()).await.unwrap();
    let received = tracker.received.lock().unwrap().clone();
    assert_eq!(
        i64::from_be_bytes(received[0][..8].try_into().unwrap()),
        0x0417_2710_1980
    );
    let announce = received.iter().find(|p| p.len() == 98).unwrap();
    let int64 = |at: usize| i64::from_be_bytes(announce[at..at + 8].try_into().unwrap());
    let int32 = |at: usize| i32::from_be_bytes(announce[at..at + 4].try_into().unwrap());
    assert_eq!(announce[..8], [1, 2, 3, 4, 5, 6, 7, 8]);
    assert_eq!(announce[16..36], (1..=20).collect::<Vec<u8>>()[..]);
    assert_eq!(&announce[36..56], b"-qB5030-abcdefghijkl");
    assert_eq!(int64(56), 50);
    assert_eq!(int64(64), 900);
    assert_eq!(int64(72), 100);
    assert_eq!(int32(80), 2);
    assert_eq!(int32(88), 0x0A0B_0C0D);
    assert_eq!(int32(92), 80);
    assert_eq!(u16::from_be_bytes([announce[96], announce[97]]), 51413);
}

#[tokio::test]
async fn scrapes() {
    let tracker = FakeUdpTracker::start(serve_protocol).await;
    let info_hash: Vec<u8> = (1..=20).collect();
    let url = TrackerUrl::parse(&format!("udp://127.0.0.1:{}/scrape?{INFO_HASH_QUERY}", tracker.port)).unwrap();
    let scrape = ScrapeResponse::parse(&client().request(&url, &profile()).await.unwrap(), &info_hash).unwrap();
    assert_eq!((scrape.seeders, scrape.leechers, scrape.downloaded), (7, 2, 30));
}

#[tokio::test]
async fn a_tracker_error_is_a_refusal() {
    let tracker = FakeUdpTracker::start(|request| {
        Some(if request.len() == 16 {
            reply(0, request, &[&[1, 2, 3, 4, 5, 6, 7, 8]])
        } else {
            reply(3, request, &[b"unknown torrent"])
        })
    })
    .await;
    let response = AnnounceResponse::parse(&client().request(&tracker.announce_url(), &profile()).await.unwrap());
    assert_eq!(response.failure_reason.as_deref(), Some("unknown torrent"));
}

#[tokio::test]
async fn retries_when_a_packet_is_lost() {
    let first = Arc::new(AtomicBool::new(true));
    let tracker = FakeUdpTracker::start(move |request| {
        if request.len() == 16 && first.swap(false, Ordering::SeqCst) {
            None
        } else {
            serve_protocol(request)
        }
    })
    .await;
    let reply = client().request(&tracker.announce_url(), &profile()).await.unwrap();
    assert_eq!(AnnounceResponse::parse(&reply).interval, Some(1800));
}

#[tokio::test]
async fn gives_up_when_nobody_answers() {
    let tracker = FakeUdpTracker::start(|_| None).await;
    let error = client().request(&tracker.announce_url(), &profile()).await.unwrap_err();
    assert!(error.0.contains("did not answer"));
}

#[tokio::test]
async fn ignores_answers_to_another_transaction() {
    let tracker = FakeUdpTracker::start(|request| {
        let mut answer = serve_protocol(request)?;
        answer[7] ^= 0xFF;
        Some(answer)
    })
    .await;
    assert!(client().request(&tracker.announce_url(), &profile()).await.is_err());
}

#[tokio::test]
async fn a_peer_id_that_does_not_fit_in_twenty_bytes_is_explained() {
    let url = TrackerUrl::parse(&format!(
        "udp://127.0.0.1:1/announce?{INFO_HASH_QUERY}&peer_id=short&port=1"
    ))
    .unwrap();
    let error = client().request(&url, &profile()).await.unwrap_err();
    assert!(error.0.contains("peer_id"));
}

struct Recorder(AtomicUsize);

impl TrackerClient for Recorder {
    fn request<'a>(&'a self, _url: &'a TrackerUrl, _profile: &'a ClientProfile) -> TrackerFuture<'a> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Box::pin(async { Ok::<_, TrackerError>(BDict::new()) })
    }
}

#[tokio::test]
async fn the_dispatcher_picks_the_transport_from_the_scheme() {
    let dispatcher = DispatchingTrackerClient {
        http: Recorder(AtomicUsize::new(0)),
        udp: Recorder(AtomicUsize::new(0)),
    };
    for url in [
        "http://t.example/announce",
        "https://t.example/announce",
        "udp://t.example:80/announce",
    ] {
        dispatcher
            .request(&TrackerUrl::parse(url).unwrap(), &profile())
            .await
            .unwrap();
    }
    assert_eq!(dispatcher.http.0.load(Ordering::SeqCst), 2);
    assert_eq!(dispatcher.udp.0.load(Ordering::SeqCst), 1);
}
