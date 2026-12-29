use std::time::Duration;

use ratiomaster_core::net::peer_listener::PeerListenerRegistry;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

const PEER_ID: &[u8; 20] = b"-TS0100-abcdefghijkl";

fn info_hash() -> [u8; 20] {
    std::array::from_fn(|i| u8::try_from(i + 1).unwrap())
}

fn handshake(info_hash: &[u8; 20]) -> Vec<u8> {
    let mut data = vec![0u8; 68];
    data[0] = 19;
    data[1..20].copy_from_slice(b"BitTorrent protocol");
    data[28..48].copy_from_slice(info_hash);
    data[48..68].copy_from_slice(b"-XX0000-000000000000");
    data
}

async fn exchange(port: u16, request: &[u8]) -> Vec<u8> {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    stream.write_all(request).await.unwrap();
    let mut received = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(5), stream.read_to_end(&mut received)).await;
    received
}

#[tokio::test]
async fn answers_a_handshake_for_its_torrent() {
    let registry = PeerListenerRegistry::new();
    let registration = registry.register(0, info_hash(), PEER_ID).unwrap();
    let reply = exchange(registration.port(), &handshake(&info_hash())).await;
    assert_eq!(reply.len(), 68);
    assert_eq!(reply[0], 19);
    assert_eq!(&reply[1..20], b"BitTorrent protocol");
    assert_eq!(reply[20..28], [0; 8]);
    assert_eq!(reply[28..48], info_hash());
    assert_eq!(&reply[48..68], PEER_ID);
}

#[tokio::test]
async fn ignores_a_handshake_for_another_torrent() {
    let registry = PeerListenerRegistry::new();
    let registration = registry.register(0, info_hash(), PEER_ID).unwrap();
    assert!(exchange(registration.port(), &handshake(&[0; 20])).await.is_empty());
}

#[tokio::test]
async fn ignores_garbage() {
    let registry = PeerListenerRegistry::new();
    let registration = registry.register(0, info_hash(), PEER_ID).unwrap();
    assert!(exchange(registration.port(), &[0; 68]).await.is_empty());
}

#[tokio::test]
async fn returns_none_when_the_port_is_taken() {
    let first = PeerListenerRegistry::new();
    let registration = first.register(0, info_hash(), PEER_ID).unwrap();
    assert!(
        PeerListenerRegistry::new()
            .register(registration.port(), info_hash(), PEER_ID)
            .is_none()
    );
}

#[tokio::test]
async fn stops_accepting_after_release() {
    let registry = PeerListenerRegistry::new();
    let registration = registry.register(0, info_hash(), PEER_ID).unwrap();
    let port = registration.port();
    registration.release().await;
    assert!(!registry.is_listening(port));
    assert!(TcpStream::connect(("127.0.0.1", port)).await.is_err());
}

#[tokio::test]
async fn two_torrents_on_one_port_answer_with_their_own_peer_id() {
    let registry = PeerListenerRegistry::new();
    let other: [u8; 20] = [9; 20];
    let a = registry.register(0, info_hash(), b"-AA0100-aaaaaaaaaaaa").unwrap();
    let b = registry.register(a.port(), other, b"-BB0100-bbbbbbbbbbbb").unwrap();
    assert_eq!(a.port(), b.port());
    assert_eq!(
        &exchange(a.port(), &handshake(&info_hash())).await[48..68],
        b"-AA0100-aaaaaaaaaaaa"
    );
    assert_eq!(
        &exchange(a.port(), &handshake(&other)).await[48..68],
        b"-BB0100-bbbbbbbbbbbb"
    );
    let port = a.port();
    a.release().await;
    assert!(registry.is_listening(port));
    b.release().await;
    assert!(!registry.is_listening(port));
}

#[tokio::test]
async fn a_peer_that_sends_more_and_reads_late_still_gets_the_answer() {
    let registry = PeerListenerRegistry::new();
    let registration = registry.register(0, info_hash(), PEER_ID).unwrap();
    let mut stream = TcpStream::connect(("127.0.0.1", registration.port())).await.unwrap();
    let mut request = handshake(&info_hash());
    request.extend(vec![7u8; 300]);
    stream.write_all(&request).await.unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    let mut reply = vec![0u8; 68];
    stream.read_exact(&mut reply).await.unwrap();
    assert_eq!(&reply[48..68], PEER_ID);
}

#[tokio::test]
async fn a_handshake_without_peer_id_is_already_answered() {
    let registry = PeerListenerRegistry::new();
    let registration = registry.register(0, info_hash(), PEER_ID).unwrap();
    let mut stream = TcpStream::connect(("127.0.0.1", registration.port())).await.unwrap();
    stream.write_all(&handshake(&info_hash())[..48]).await.unwrap();
    let mut reply = vec![0u8; 68];
    tokio::time::timeout(Duration::from_secs(3), stream.read_exact(&mut reply))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(&reply[48..68], PEER_ID);
}

#[tokio::test]
async fn still_answers_after_many_idle_connections() {
    let registry = PeerListenerRegistry::new();
    let registration = registry.register(0, info_hash(), PEER_ID).unwrap();
    let mut idle = Vec::new();
    for _ in 0..100 {
        idle.push(TcpStream::connect(("127.0.0.1", registration.port())).await.unwrap());
    }
    tokio::time::sleep(Duration::from_secs(7)).await;
    let reply = exchange(registration.port(), &handshake(&info_hash())).await;
    assert_eq!(reply.len(), 68);
    drop(idle);
}
