//! Bencode values and a strict parser that keeps the raw bytes of every dictionary.

use std::collections::BTreeMap;
use std::fmt;

const MAX_DEPTH: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BValue {
    String(Vec<u8>),
    Integer(i64),
    List(Vec<BValue>),
    Dict(BDict),
}

/// A dictionary whose keys are raw bytes, so binary keys (scrape info hashes) survive.
#[derive(Debug, Clone, Default)]
pub struct BDict {
    entries: BTreeMap<Vec<u8>, BValue>,
    raw: Vec<u8>,
}

impl PartialEq for BDict {
    fn eq(&self, other: &Self) -> bool {
        self.entries == other.entries
    }
}

impl Eq for BDict {}

impl BDict {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The exact bytes this dictionary was parsed from; empty for dictionaries built in code.
    #[must_use]
    pub fn raw(&self) -> &[u8] {
        &self.raw
    }

    pub fn insert(&mut self, key: impl Into<Vec<u8>>, value: BValue) {
        self.entries.insert(key.into(), value);
    }

    #[must_use]
    pub fn with(mut self, key: impl Into<Vec<u8>>, value: impl Into<BValue>) -> Self {
        self.insert(key, value.into());
        self
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn keys(&self) -> impl Iterator<Item = &[u8]> {
        self.entries.keys().map(Vec::as_slice)
    }

    #[must_use]
    pub fn contains_key(&self, key: impl AsRef<[u8]>) -> bool {
        self.entries.contains_key(key.as_ref())
    }

    #[must_use]
    pub fn get(&self, key: impl AsRef<[u8]>) -> Option<&BValue> {
        self.entries.get(key.as_ref())
    }

    #[must_use]
    pub fn get_dict(&self, key: impl AsRef<[u8]>) -> Option<&BDict> {
        match self.get(key) {
            Some(BValue::Dict(dict)) => Some(dict),
            _ => None,
        }
    }

    #[must_use]
    pub fn get_list(&self, key: impl AsRef<[u8]>) -> Option<&[BValue]> {
        match self.get(key) {
            Some(BValue::List(items)) => Some(items),
            _ => None,
        }
    }

    #[must_use]
    pub fn get_int(&self, key: impl AsRef<[u8]>) -> Option<i64> {
        match self.get(key) {
            Some(BValue::Integer(value)) => Some(*value),
            _ => None,
        }
    }

    #[must_use]
    pub fn get_bytes(&self, key: impl AsRef<[u8]>) -> Option<&[u8]> {
        match self.get(key) {
            Some(BValue::String(bytes)) => Some(bytes),
            _ => None,
        }
    }

    /// The string value decoded as UTF-8, lossily.
    #[must_use]
    pub fn get_str(&self, key: impl AsRef<[u8]>) -> Option<String> {
        self.get_bytes(key)
            .map(|bytes| String::from_utf8_lossy(bytes).into_owned())
    }

    pub fn iter(&self) -> impl Iterator<Item = (&[u8], &BValue)> {
        self.entries.iter().map(|(key, value)| (key.as_slice(), value))
    }
}

impl From<&str> for BValue {
    fn from(text: &str) -> Self {
        BValue::String(text.as_bytes().to_vec())
    }
}

impl From<String> for BValue {
    fn from(text: String) -> Self {
        BValue::String(text.into_bytes())
    }
}

impl From<Vec<u8>> for BValue {
    fn from(bytes: Vec<u8>) -> Self {
        BValue::String(bytes)
    }
}

impl From<&[u8]> for BValue {
    fn from(bytes: &[u8]) -> Self {
        BValue::String(bytes.to_vec())
    }
}

impl From<i64> for BValue {
    fn from(value: i64) -> Self {
        BValue::Integer(value)
    }
}

impl From<BDict> for BValue {
    fn from(dict: BDict) -> Self {
        BValue::Dict(dict)
    }
}

impl From<Vec<BValue>> for BValue {
    fn from(items: Vec<BValue>) -> Self {
        BValue::List(items)
    }
}

impl BValue {
    /// Encodes the value; dictionary keys are written in byte order.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        self.write_to(&mut out);
        out
    }

    fn write_to(&self, out: &mut Vec<u8>) {
        match self {
            BValue::String(bytes) => write_string(out, bytes),
            BValue::Integer(value) => {
                out.push(b'i');
                out.extend_from_slice(value.to_string().as_bytes());
                out.push(b'e');
            }
            BValue::List(items) => {
                out.push(b'l');
                for item in items {
                    item.write_to(out);
                }
                out.push(b'e');
            }
            BValue::Dict(dict) => {
                out.push(b'd');
                for (key, value) in &dict.entries {
                    write_string(out, key);
                    value.write_to(out);
                }
                out.push(b'e');
            }
        }
    }

    #[must_use]
    pub fn as_dict(&self) -> Option<&BDict> {
        match self {
            BValue::Dict(dict) => Some(dict),
            _ => None,
        }
    }
}

fn write_string(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend_from_slice(bytes.len().to_string().as_bytes());
    out.push(b':');
    out.extend_from_slice(bytes);
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BencodeError {
    pub message: String,
    pub position: usize,
}

impl fmt::Display for BencodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} (at byte {})", self.message, self.position)
    }
}

impl std::error::Error for BencodeError {}

/// Parses one value from the start of `data`. Bytes after the root value are ignored, as clients do.
pub fn parse(data: &[u8]) -> Result<BValue, BencodeError> {
    Reader { data, position: 0 }.read_value(0)
}

pub fn parse_dict(data: &[u8]) -> Result<BDict, BencodeError> {
    match parse(data)? {
        BValue::Dict(dict) => Ok(dict),
        _ => Err(error("Root value is not a dictionary", 0)),
    }
}

fn error(message: impl Into<String>, position: usize) -> BencodeError {
    BencodeError {
        message: message.into(),
        position,
    }
}

struct Reader<'a> {
    data: &'a [u8],
    position: usize,
}

impl Reader<'_> {
    fn read_value(&mut self, depth: usize) -> Result<BValue, BencodeError> {
        if depth > MAX_DEPTH {
            return Err(error("Nesting is too deep", self.position));
        }
        match self.peek()? {
            b'd' => self.read_dict(depth).map(BValue::Dict),
            b'l' => self.read_list(depth),
            b'i' => self.read_integer(),
            b'0'..=b'9' => self.read_string().map(BValue::String),
            other => Err(error(format!("Unexpected byte 0x{other:02X}"), self.position)),
        }
    }

    fn peek(&self) -> Result<u8, BencodeError> {
        self.data
            .get(self.position)
            .copied()
            .ok_or_else(|| error("Unexpected end of data", self.position))
    }

    fn read_dict(&mut self, depth: usize) -> Result<BDict, BencodeError> {
        let start = self.position;
        self.position += 1;
        let mut entries = BTreeMap::new();
        while self.peek()? != b'e' {
            if !self.peek()?.is_ascii_digit() {
                return Err(error("Dictionary key must be a string", self.position));
            }
            let key = self.read_string()?;
            let value = self.read_value(depth + 1)?;
            entries.insert(key, value);
        }
        self.position += 1;
        Ok(BDict {
            entries,
            raw: self.data[start..self.position].to_vec(),
        })
    }

    fn read_list(&mut self, depth: usize) -> Result<BValue, BencodeError> {
        self.position += 1;
        let mut items = Vec::new();
        while self.peek()? != b'e' {
            items.push(self.read_value(depth + 1)?);
        }
        self.position += 1;
        Ok(BValue::List(items))
    }

    fn read_integer(&mut self) -> Result<BValue, BencodeError> {
        let start = self.position;
        self.position += 1;
        let rest = &self.data[self.position..];
        let Some(end) = rest.iter().position(|&b| b == b'e') else {
            return Err(error("Unterminated integer", start));
        };
        let digits = &rest[..end];
        let text = String::from_utf8_lossy(digits).replace('\u{FFFD}', "?");
        let leading_zero = digits.len() > 1 && digits[0] == b'0';
        let negative_leading_zero = digits.len() > 1 && digits[0] == b'-' && digits[1] == b'0';
        let valid_chars = digits
            .iter()
            .enumerate()
            .all(|(i, b)| b.is_ascii_digit() || (i == 0 && *b == b'-'));
        let number = if digits.is_empty() || leading_zero || negative_leading_zero || !valid_chars {
            None
        } else {
            text.parse::<i64>().ok()
        };
        let Some(number) = number else {
            return Err(error(format!("Invalid integer '{text}'"), start));
        };
        self.position += end + 1;
        Ok(BValue::Integer(number))
    }

    fn read_string(&mut self) -> Result<Vec<u8>, BencodeError> {
        let start = self.position;
        let rest = &self.data[self.position..];
        let colon = rest.iter().position(|&b| b == b':');
        let colon = match colon {
            Some(index) if (1..=10).contains(&index) => index,
            _ => return Err(error("Invalid string length prefix", start)),
        };
        let prefix = &rest[..colon];
        let prefix_text = String::from_utf8_lossy(prefix).into_owned();
        let length = if (prefix.len() > 1 && prefix[0] == b'0') || !prefix.iter().all(u8::is_ascii_digit) {
            None
        } else {
            prefix_text.parse::<i32>().ok()
        };
        let Some(length) = length else {
            return Err(error(format!("Invalid string length '{prefix_text}'"), start));
        };
        self.position += colon + 1;
        let length = usize::try_from(length).unwrap_or(usize::MAX);
        if length > self.data.len() - self.position {
            return Err(error("String is longer than the remaining data", start));
        }
        let value = self.data[self.position..self.position + length].to_vec();
        self.position += length;
        Ok(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;

    #[rstest]
    #[case(b"i42e", 42)]
    #[case(b"i-7e", -7)]
    #[case(b"i0e", 0)]
    #[case(b"i-9223372036854775808e", i64::MIN)]
    fn parses_integers(#[case] data: &[u8], #[case] expected: i64) {
        assert_eq!(parse(data).unwrap(), BValue::Integer(expected));
    }

    #[rstest]
    #[case(b"i03e")]
    #[case(b"i-0e")]
    #[case(b"i+5e")]
    #[case(b"ie")]
    #[case(b"i12")]
    #[case(b"i1x2e")]
    #[case(b"i 1e")]
    #[case(b"i99999999999999999999e")]
    fn rejects_invalid_integers(#[case] data: &[u8]) {
        assert!(parse(data).is_err());
    }

    #[test]
    fn parses_binary_strings() {
        assert_eq!(
            parse(b"3:\x00\xFF\x80").unwrap(),
            BValue::String(vec![0x00, 0xFF, 0x80])
        );
    }

    #[rstest]
    #[case(b"5:abc")]
    #[case(b"03:abc")]
    #[case(b":abc")]
    #[case(b"99999999999:a")]
    fn rejects_invalid_strings(#[case] data: &[u8]) {
        assert!(parse(data).is_err());
    }

    #[test]
    fn parses_nested_structures() {
        let dict = parse_dict(b"d1:ai1e1:bl3:foo3:bare1:cd1:xi2eee").unwrap();
        assert_eq!(dict.get_int("a"), Some(1));
        let list = dict.get_list("b").unwrap();
        assert_eq!(list, &[BValue::from("foo"), BValue::from("bar")]);
        assert_eq!(dict.get_dict("c").unwrap().get_int("x"), Some(2));
    }

    #[test]
    fn raw_keeps_the_original_bytes_while_encode_sorts_keys() {
        let dict = parse_dict(b"d1:bi1e1:ai2ee").unwrap();
        assert_eq!(dict.raw(), b"d1:bi1e1:ai2ee");
        assert_eq!(BValue::Dict(dict).encode(), b"d1:ai2e1:bi1ee");
    }

    #[test]
    fn binary_keys_survive() {
        let key: Vec<u8> = (200..220).collect();
        let mut data = b"d20:".to_vec();
        data.extend_from_slice(&key);
        data.extend_from_slice(b"i5ee");
        let dict = parse_dict(&data).unwrap();
        assert_eq!(dict.get_int(&key), Some(5));
        assert_eq!(BValue::Dict(dict).encode(), data);
    }

    #[rstest]
    #[case(b"")]
    #[case(b"d")]
    #[case(b"l")]
    #[case(b"di1ei2ee")]
    #[case(b"x")]
    fn rejects_malformed_data(#[case] data: &[u8]) {
        assert!(parse(data).is_err());
    }

    #[test]
    fn rejects_deep_nesting() {
        let mut data = vec![b'l'; 200];
        data.extend(vec![b'e'; 200]);
        let error = parse(&data).unwrap_err();
        assert!(error.message.contains("too deep"));
    }

    #[test]
    fn accepts_the_maximum_depth() {
        let mut data = vec![b'l'; MAX_DEPTH + 1];
        data.extend(vec![b'e'; MAX_DEPTH + 1]);
        assert!(parse(&data).is_ok());
    }

    #[test]
    fn ignores_trailing_bytes() {
        assert_eq!(parse_dict(b"d1:ai1ee\r\n").unwrap().get_int("a"), Some(1));
    }

    #[test]
    fn parse_dict_rejects_other_roots() {
        assert_eq!(
            parse_dict(b"i1e").unwrap_err().message,
            "Root value is not a dictionary"
        );
    }

    #[test]
    fn duplicate_keys_keep_the_last_value() {
        assert_eq!(parse_dict(b"d1:ai1e1:ai2ee").unwrap().get_int("a"), Some(2));
    }

    #[test]
    fn errors_report_their_position() {
        assert_eq!(
            parse(b"l1:ai03ee").unwrap_err().to_string(),
            "Invalid integer '03' (at byte 4)"
        );
    }
}
