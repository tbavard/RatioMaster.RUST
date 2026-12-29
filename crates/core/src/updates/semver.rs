//! Semantic Versioning 2.0 versions; build metadata after '+' is ignored.

use std::cmp::Ordering;
use std::fmt;
use std::str::FromStr;

#[derive(Debug, Clone)]
pub struct SemanticVersion {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
    pub pre_release: Vec<String>,
}

impl SemanticVersion {
    /// Accepts "2", "2.1", "2.1.3", "v2.1.3", "2.1.3-beta.1" and "2.1.3+build".
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let mut span = text.trim();
        if span.is_empty() {
            return None;
        }
        if let Some(rest) = span.strip_prefix(['v', 'V']) {
            span = rest;
        }
        if let Some(plus) = span.find('+') {
            span = &span[..plus];
        }
        let mut pre_release = Vec::new();
        if let Some(dash) = span.find('-') {
            pre_release = span[dash + 1..].split('.').map(str::to_owned).collect();
            span = &span[..dash];
            let valid = |id: &String| !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
            if !pre_release.iter().all(valid) {
                return None;
            }
        }
        let parts: Vec<&str> = span.split('.').collect();
        if parts.len() > 3 {
            return None;
        }
        let mut numbers = [0u32; 3];
        for (slot, part) in numbers.iter_mut().zip(&parts) {
            if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            *slot = part.parse::<i32>().ok().and_then(|v| u32::try_from(v).ok())?;
        }
        Some(Self {
            major: numbers[0],
            minor: numbers[1],
            patch: numbers[2],
            pre_release,
        })
    }

    #[must_use]
    pub fn is_pre_release(&self) -> bool {
        !self.pre_release.is_empty()
    }
}

impl FromStr for SemanticVersion {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Self::parse(text).ok_or_else(|| format!("'{text}' is not a valid version."))
    }
}

impl fmt::Display for SemanticVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        if self.is_pre_release() {
            write!(f, "-{}", self.pre_release.join("."))?;
        }
        Ok(())
    }
}

impl Ord for SemanticVersion {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then_with(|| compare_pre_release(&self.pre_release, &other.pre_release))
    }
}

impl PartialOrd for SemanticVersion {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for SemanticVersion {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for SemanticVersion {}

fn compare_pre_release(left: &[String], right: &[String]) -> Ordering {
    if left.is_empty() || right.is_empty() {
        // A version without a pre-release tag is newer than the same version with one.
        return right.len().cmp(&left.len());
    }
    for (l, r) in left.iter().zip(right) {
        let numeric = |s: &str| {
            if s.bytes().all(|b| b.is_ascii_digit()) {
                s.parse::<u64>().ok()
            } else {
                None
            }
        };
        let result = match (numeric(l), numeric(r)) {
            (Some(a), Some(b)) => a.cmp(&b),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => l.as_bytes().cmp(r.as_bytes()),
        };
        if result != Ordering::Equal {
            return result;
        }
    }
    left.len().cmp(&right.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;

    fn v(text: &str) -> SemanticVersion {
        text.parse().unwrap()
    }

    #[rstest]
    #[case("2.0.0", "2.0.0")]
    #[case("v2.1.3", "2.1.3")]
    #[case("V2.1.3", "2.1.3")]
    #[case("2", "2.0.0")]
    #[case("2.5", "2.5.0")]
    #[case("2.0.0-beta.1", "2.0.0-beta.1")]
    #[case("v2.0.0-rc.2+abc123", "2.0.0-rc.2")]
    #[case("2.0.0+3389d819a674f369", "2.0.0")]
    #[case("  1.2.3  ", "1.2.3")]
    fn parses_common_forms(#[case] text: &str, #[case] expected: &str) {
        assert_eq!(v(text).to_string(), expected);
    }

    #[rstest]
    #[case("")]
    #[case("   ")]
    #[case("latest")]
    #[case("1.2.3.4")]
    #[case("1..3")]
    #[case("a.b.c")]
    #[case("1.2.3-")]
    #[case("1.2.3-beta..1")]
    #[case("1.2.3-be ta")]
    #[case("-1.0.0")]
    fn rejects_invalid_versions(#[case] text: &str) {
        assert!(SemanticVersion::parse(text).is_none());
        assert!(text.parse::<SemanticVersion>().is_err());
    }

    #[test]
    fn follows_the_precedence_order_of_the_specification() {
        let ordered = [
            "1.0.0-alpha",
            "1.0.0-alpha.1",
            "1.0.0-alpha.beta",
            "1.0.0-beta",
            "1.0.0-beta.2",
            "1.0.0-beta.11",
            "1.0.0-rc.1",
            "1.0.0",
            "1.0.1",
            "1.1.0",
            "2.0.0",
        ];
        let mut versions: Vec<_> = ordered.iter().rev().map(|t| v(t)).collect();
        versions.sort();
        let sorted: Vec<_> = versions.iter().map(ToString::to_string).collect();
        assert_eq!(sorted, ordered);
    }

    #[test]
    fn numbers_are_compared_as_numbers_not_text() {
        assert!(v("1.10.0") > v("1.9.0"));
        assert!(v("2.0.0-beta.11") > v("2.0.0-beta.2"));
    }

    #[test]
    fn a_release_is_newer_than_its_pre_release() {
        assert!(v("2.0.0") > v("2.0.0-beta.1"));
        assert!(v("2.0.0-beta.1") < v("2.0.0"));
    }

    #[test]
    fn build_metadata_does_not_change_equality() {
        assert_eq!(v("2.0.0+abc"), v("2.0.0+def"));
        assert_eq!(v("2.0.0"), v("v2.0.0+x"));
        assert_ne!(v("2.0.0"), v("2.0.1"));
    }

    #[test]
    fn flags_pre_releases() {
        assert!(v("2.0.0-beta.1").is_pre_release());
        assert!(!v("2.0.0").is_pre_release());
    }
}
