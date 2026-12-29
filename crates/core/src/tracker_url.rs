//! Tracker addresses that keep their original text, so the escaping a tracker expects reaches it unchanged.

use std::fmt;

#[derive(Debug, Clone)]
pub struct TrackerUrl {
    original: String,
    parsed: url::Url,
}

impl TrackerUrl {
    /// Parses an absolute address; the trimmed text is kept as the wire form.
    pub fn parse(text: &str) -> Option<Self> {
        let original = text.trim().to_owned();
        let parsed = url::Url::parse(&original).ok()?;
        if parsed.cannot_be_a_base() || parsed.host_str().is_none_or(str::is_empty) {
            return None;
        }
        Some(Self { original, parsed })
    }

    /// The text exactly as it goes on the wire.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.original
    }

    #[must_use]
    pub fn scheme(&self) -> &str {
        self.parsed.scheme()
    }

    /// The host name, lower-cased; IPv6 addresses keep their brackets.
    #[must_use]
    pub fn host(&self) -> String {
        match self.parsed.host() {
            Some(url::Host::Ipv6(address)) => format!("[{address}]"),
            Some(host) => host.to_string().to_ascii_lowercase(),
            None => String::new(),
        }
    }

    /// The host name to resolve, without IPv6 brackets.
    #[must_use]
    pub fn dns_host(&self) -> String {
        match self.parsed.host() {
            Some(url::Host::Ipv6(address)) => address.to_string(),
            Some(host) => host.to_string().to_ascii_lowercase(),
            None => String::new(),
        }
    }

    #[must_use]
    pub fn port(&self) -> Option<u16> {
        self.parsed.port_or_known_default()
    }

    #[must_use]
    pub fn is_default_port(&self) -> bool {
        match self.parsed.port() {
            None => true,
            Some(port) => {
                self.parsed.port_or_known_default() == Some(port) && default_port(self.scheme()) == Some(port)
            }
        }
    }

    #[must_use]
    pub fn path(&self) -> &str {
        self.parsed.path()
    }

    #[must_use]
    pub fn query(&self) -> Option<&str> {
        self.parsed.query()
    }

    /// Resolves a redirect target against this address.
    #[must_use]
    pub fn join(&self, location: &str) -> Option<Self> {
        if let Some(absolute) = Self::parse(location) {
            return Some(absolute);
        }
        let joined = self.parsed.join(location.trim()).ok()?;
        Self::parse(joined.as_str())
    }

    /// The key used to drop duplicate trackers: scheme and host ignore case, user info and fragment are ignored.
    #[must_use]
    pub fn identity_key(&self) -> String {
        let mut url = self.parsed.clone();
        url.set_fragment(None);
        let _ = url.set_username("");
        let _ = url.set_password(None);
        format!(
            "{}://{}:{}{}",
            url.scheme(),
            self.host(),
            self.port().map_or(-1, i32::from),
            &url[url::Position::BeforePath..]
        )
    }
}

fn default_port(scheme: &str) -> Option<u16> {
    match scheme {
        "http" => Some(80),
        "https" => Some(443),
        _ => None,
    }
}

impl fmt::Display for TrackerUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.original)
    }
}

impl PartialEq for TrackerUrl {
    fn eq(&self, other: &Self) -> bool {
        self.original == other.original
    }
}

impl Eq for TrackerUrl {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_original_escaping() {
        let url = TrackerUrl::parse(" http://t.example/a%2Db/announce?pk=x%2Fy ").unwrap();
        assert_eq!(url.as_str(), "http://t.example/a%2Db/announce?pk=x%2Fy");
        assert_eq!(url.host(), "t.example");
        assert!(url.is_default_port());
    }

    #[test]
    fn reads_ports_and_hosts() {
        let url = TrackerUrl::parse("udp://Tracker.Example:6969/announce").unwrap();
        assert_eq!(url.host(), "tracker.example");
        assert_eq!(url.port(), Some(6969));
        assert!(!url.is_default_port());
        let v6 = TrackerUrl::parse("http://[2001:db8::1]:8080/announce").unwrap();
        assert_eq!(v6.host(), "[2001:db8::1]");
        assert_eq!(v6.dns_host(), "2001:db8::1");
    }

    #[test]
    fn identity_ignores_case_fragment_and_default_port() {
        let a = TrackerUrl::parse("HTTP://T.example:80/announce#x").unwrap();
        let b = TrackerUrl::parse("http://t.example/announce").unwrap();
        assert_eq!(a.identity_key(), b.identity_key());
    }

    #[test]
    fn resolves_relative_redirects() {
        let url = TrackerUrl::parse("http://t.example/a/announce?x=1").unwrap();
        assert_eq!(url.join("/moved?y=2").unwrap().as_str(), "http://t.example/moved?y=2");
        assert_eq!(url.join("https://u.example/b").unwrap().as_str(), "https://u.example/b");
    }
}
