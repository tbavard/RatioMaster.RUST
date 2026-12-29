//! Tracker transport: announce addresses, HTTP(S) and UDP clients, replies.

pub mod announce_url;
pub mod http;
pub mod responses;
pub mod tls;
pub mod udp;

use futures_util::future::BoxFuture;

use crate::bencode::BDict;
use crate::clients::ClientProfile;
use crate::tracker_url::TrackerUrl;

pub use announce_url::{AnnounceEvent, AnnounceParameters, build_announce, build_scrape};
pub use responses::{AnnounceResponse, PeerEndpoint, ScrapeResponse};

/// A failure to reach a tracker or to read its answer; the message is shown to the user as is.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct TrackerError(pub String);

impl TrackerError {
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

pub type TrackerFuture<'a> = BoxFuture<'a, Result<BDict, TrackerError>>;

/// Sends one request to a tracker. Dropping the future cancels the request.
pub trait TrackerClient: Send + Sync {
    fn request<'a>(&'a self, url: &'a TrackerUrl, profile: &'a ClientProfile) -> TrackerFuture<'a>;
}

impl<T: TrackerClient + ?Sized> TrackerClient for Box<T> {
    fn request<'a>(&'a self, url: &'a TrackerUrl, profile: &'a ClientProfile) -> TrackerFuture<'a> {
        (**self).request(url, profile)
    }
}

impl<T: TrackerClient + ?Sized> TrackerClient for std::sync::Arc<T> {
    fn request<'a>(&'a self, url: &'a TrackerUrl, profile: &'a ClientProfile) -> TrackerFuture<'a> {
        (**self).request(url, profile)
    }
}

/// Sends each request over the transport its address asks for: HTTP(S) or UDP.
pub struct DispatchingTrackerClient<H, U> {
    pub http: H,
    pub udp: U,
}

impl<H: TrackerClient, U: TrackerClient> TrackerClient for DispatchingTrackerClient<H, U> {
    fn request<'a>(&'a self, url: &'a TrackerUrl, profile: &'a ClientProfile) -> TrackerFuture<'a> {
        if url.scheme() == "udp" {
            self.udp.request(url, profile)
        } else {
            self.http.request(url, profile)
        }
    }
}

/// Used for UDP trackers while a proxy is configured: UDP cannot go through it.
pub struct NoUdpThroughProxy;

impl TrackerClient for NoUdpThroughProxy {
    fn request<'a>(&'a self, _url: &'a TrackerUrl, _profile: &'a ClientProfile) -> TrackerFuture<'a> {
        Box::pin(async {
            Err(TrackerError::new(
                "UDP trackers are not used while a proxy is configured.",
            ))
        })
    }
}
