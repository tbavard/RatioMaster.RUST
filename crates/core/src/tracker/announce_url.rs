//! Builds announce and scrape addresses byte for byte like the emulated client.

use crate::clients::{ClientIdentity, ClientProfile};
use crate::percent;
use crate::tracker_url::TrackerUrl;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AnnounceEvent {
    None,
    Started,
    Stopped,
    Completed,
}

impl AnnounceEvent {
    /// The value substituted for "{event}": a full "&event=..." fragment, or nothing.
    #[must_use]
    pub fn fragment(self) -> &'static str {
        match self {
            AnnounceEvent::Started => "&event=started",
            AnnounceEvent::Stopped => "&event=stopped",
            AnnounceEvent::Completed => "&event=completed",
            AnnounceEvent::None => "",
        }
    }

    /// The word used in log messages.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            AnnounceEvent::Started => "started",
            AnnounceEvent::Stopped => "stopped",
            AnnounceEvent::Completed => "completed",
            AnnounceEvent::None => "regular",
        }
    }
}

#[derive(Debug, Clone)]
pub struct AnnounceParameters<'a> {
    pub tracker: &'a TrackerUrl,
    pub info_hash: &'a [u8],
    pub identity: &'a ClientIdentity,
    pub port: u16,
    pub uploaded: i64,
    pub downloaded: i64,
    pub left: i64,
    pub total_size: i64,
    pub num_want: i32,
    pub event: AnnounceEvent,
    pub local_ip: &'a str,
    pub tracker_id: Option<&'a [u8]>,
}

/// Peers exchange 16 KiB blocks, so real clients count both directions in whole blocks.
const BLOCK_SIZE: i64 = 0x4000;

pub fn build_announce(profile: &ClientProfile, p: &AnnounceParameters<'_>) -> Result<TrackerUrl, String> {
    let uploaded = round_down(p.uploaded, BLOCK_SIZE);
    // Only the last block of a torrent is shorter: once everything is there, the exact amount is reported.
    let downloaded = if p.left <= 0 {
        p.downloaded.max(0)
    } else {
        round_down(p.downloaded, BLOCK_SIZE)
    };
    let left = p.left.clamp(0, p.total_size.max(0));
    let mut num_want = if p.num_want > 0 {
        p.num_want
    } else if p.left <= 0 {
        profile.seeding_num_want.unwrap_or(profile.def_num_want)
    } else {
        profile.def_num_want
    };
    if p.event == AnnounceEvent::Stopped && !profile.keep_num_want_on_stop {
        num_want = 0;
    }
    let template = if p.event == AnnounceEvent::Started && !profile.local_ip_on_start {
        profile.query.replace("&natmapped=1&localip={localip}", "")
    } else {
        profile.query.clone()
    };
    let mut query = template
        .replace(
            "{infohash}",
            &percent::encode(p.info_hash, profile.hash_upper_case, &profile.unreserved),
        )
        .replace("{peerid}", &p.identity.peer_id)
        .replace("{port}", &p.port.to_string())
        .replace("{uploaded}", &uploaded.to_string())
        .replace("{downloaded}", &downloaded.to_string())
        .replace("{left}", &left.to_string())
        .replace("{numwant}", &num_want.to_string())
        .replace("{key}", &p.identity.key)
        .replace("{localip}", p.local_ip)
        .replace("{event}", p.event.fragment());
    // BEP 3: the "tracker id" a tracker gave is sent back to it with the next announces.
    if let Some(id) = p.tracker_id.filter(|id| !id.is_empty()) {
        query.push_str("&trackerid=");
        query.push_str(&percent::encode(id, profile.hash_upper_case, &profile.unreserved));
    }
    let url = append(p.tracker.as_str(), &query);
    TrackerUrl::parse(&url).ok_or_else(|| format!("Invalid announce address '{url}'."))
}

/// The BEP 48 scrape address: the last path segment must start with "announce".
#[must_use]
pub fn build_scrape(profile: &ClientProfile, announce: &TrackerUrl, info_hash: &[u8]) -> Option<TrackerUrl> {
    let url = announce.as_str();
    let (path_part, query_part) = match url.find('?') {
        Some(index) => (&url[..index], &url[index..]),
        None => (url, ""),
    };
    let slash = path_part.rfind('/')?;
    let segment = &path_part[slash + 1..];
    const WORD: &str = "announce";
    if segment.len() < WORD.len()
        || !segment.is_char_boundary(WORD.len())
        || !segment[..WORD.len()].eq_ignore_ascii_case(WORD)
    {
        return None;
    }
    let scrape = format!("{}scrape{}{}", &path_part[..=slash], &segment[WORD.len()..], query_part);
    let encoded = percent::encode(info_hash, profile.hash_upper_case, &profile.unreserved);
    TrackerUrl::parse(&append(&scrape, &format!("info_hash={encoded}")))
}

fn append(url: &str, query: &str) -> String {
    format!("{url}{}{query}", if url.contains('?') { '&' } else { '?' })
}

fn round_down(value: i64, granularity: i64) -> i64 {
    if value <= 0 {
        0
    } else {
        value / granularity * granularity
    }
}
