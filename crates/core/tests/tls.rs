#[path = "support/raw_http_server.rs"]
mod raw_http_server;

use std::sync::Arc;
use std::time::Duration;

use ratiomaster_core::clients::ClientProfile;
use ratiomaster_core::net::ProxySettings;
use ratiomaster_core::tracker::TrackerClient;
use ratiomaster_core::tracker::http::HttpTrackerClient;
use ratiomaster_core::tracker_url::TrackerUrl;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;

/// An HTTPS server with a self-signed certificate for "localhost"; it records the SNI it receives.
async fn start_server() -> (u16, tokio::sync::oneshot::Receiver<Option<String>>) {
    let certified = rcgen::generate_simple_self_signed(vec!["localhost".to_owned()]).unwrap();
    let cert = CertificateDer::from(certified.cert.der().to_vec());
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(certified.signing_key.serialize_der()));
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![cert], key)
        .unwrap();
    let acceptor = TlsAcceptor::from(Arc::new(config));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let (sender, receiver) = tokio::sync::oneshot::channel();
    tokio::spawn(async move {
        let mut sender = Some(sender);
        while let Ok((stream, _)) = listener.accept().await {
            let Ok(mut tls) = acceptor.accept(stream).await else {
                continue;
            };
            if let Some(sender) = sender.take() {
                let _ = sender.send(tls.get_ref().1.server_name().map(str::to_owned));
            }
            let mut buffer = [0u8; 4096];
            let _ = tls.read(&mut buffer).await;
            let _ = tls.write_all(&raw_http_server::ok(b"d8:completei8ee", "")).await;
            let _ = tls.shutdown().await;
        }
    });
    (port, receiver)
}

fn profile() -> ClientProfile {
    ClientProfile {
        name: "x".into(),
        headers: "Host: {host}\r\n".into(),
        ..ClientProfile::default()
    }
}

#[tokio::test]
async fn an_untrusted_certificate_is_refused_by_default() {
    let (port, _) = start_server().await;
    let url = TrackerUrl::parse(&format!("https://localhost:{port}/announce")).unwrap();
    let client = HttpTrackerClient::new(ProxySettings::default(), false).with_timeout(Duration::from_secs(10));
    let error = client.request(&url, &profile()).await.unwrap_err();
    assert!(error.0.starts_with("Could not reach the tracker"), "{}", error.0);
}

#[tokio::test]
async fn an_untrusted_certificate_is_accepted_on_request_and_sni_is_sent() {
    let (port, sni) = start_server().await;
    let url = TrackerUrl::parse(&format!("https://localhost:{port}/announce")).unwrap();
    let client = HttpTrackerClient::new(ProxySettings::default(), true).with_timeout(Duration::from_secs(10));
    let reply = client.request(&url, &profile()).await.unwrap();
    assert_eq!(reply.get_int("complete"), Some(8));
    assert_eq!(sni.await.unwrap().as_deref(), Some("localhost"));
}
