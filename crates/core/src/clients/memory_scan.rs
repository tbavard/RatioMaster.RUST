//! Extracts the identity from an announce request found in the memory of a running client.

use std::sync::LazyLock;

use regex::bytes::Regex;

/// Identity values recovered from a running client; text values stay percent-encoded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientIdentityHint {
    pub peer_id: Option<String>,
    pub key: Option<String>,
    pub port: Option<i32>,
    pub num_want: Option<i32>,
}

static PEER_ID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?-u)[?&]peer_id=(.+?)(?:[& ]|\n?\z)").unwrap());
static KEY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?-u)[?&]key=(.+?)(?:[& ]|\n?\z)").unwrap());
static PORT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?-u)[?&]port=([0-9]+)").unwrap());
static NUM_WANT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?-u)[?&]numwant=([0-9]+)").unwrap());

/// Extracts the identity from bytes containing an announce query string, or `None` when none is present.
#[must_use]
pub fn extract(data: &[u8]) -> Option<ClientIdentityHint> {
    let peer_id = capture(&PEER_ID, data);
    let key = capture(&KEY, data);
    if peer_id.is_none() && key.is_none() {
        return None;
    }
    Some(ClientIdentityHint {
        peer_id,
        key,
        port: capture(&PORT, data).and_then(|v| v.parse().ok()),
        num_want: capture(&NUM_WANT, data).and_then(|v| v.parse().ok()),
    })
}

fn capture(pattern: &Regex, data: &[u8]) -> Option<String> {
    let captures = pattern.captures(data)?;
    Some(captures.get(1)?.as_bytes().iter().map(|&b| char::from(b)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    const REQUEST: &[u8] =
        b"GET /announce?info_hash=%AA%BB&peer_id=-UT3320-ab%00cd&port=51413&uploaded=0&key=ABCD1234&numwant=200&compact=1 HTTP/1.1";

    #[test]
    fn extracts_the_identity_of_an_announce() {
        let hint = extract(REQUEST).unwrap();
        assert_eq!(hint.peer_id.as_deref(), Some("-UT3320-ab%00cd"));
        assert_eq!(hint.key.as_deref(), Some("ABCD1234"));
        assert_eq!(hint.port, Some(51413));
        assert_eq!(hint.num_want, Some(200));
    }

    #[test]
    fn a_value_stops_at_a_space() {
        let hint = extract(b"GET /a?peer_id=-UT3320-abcdefghijkl HTTP/1.1").unwrap();
        assert_eq!(hint.peer_id.as_deref(), Some("-UT3320-abcdefghijkl"));
    }

    #[test]
    fn returns_none_without_peer_id_or_key() {
        assert!(extract(b"GET /announce?info_hash=%AA&port=1 HTTP/1.1").is_none());
    }

    #[test]
    fn tolerates_binary_noise_around_the_request() {
        let mut data = vec![0u8; 64];
        data.extend_from_slice(REQUEST);
        data.extend(vec![0u8; 64]);
        assert_eq!(extract(&data).unwrap().key.as_deref(), Some("ABCD1234"));
    }

    #[test]
    fn a_value_may_end_the_text() {
        assert_eq!(extract(b"&key=XYZ\n").unwrap().key.as_deref(), Some("XYZ"));
        assert_eq!(extract(b"&key=XYZ").unwrap().key.as_deref(), Some("XYZ"));
    }
}
