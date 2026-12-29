//! Percent-encoding with the per-client rules for which characters stay literal.

/// Escapes every byte except ASCII letters, digits and the ASCII characters listed in `unreserved`.
#[must_use]
pub fn encode(bytes: &[u8], upper_case_hex: bool, unreserved: &str) -> String {
    let digits: &[u8; 16] = if upper_case_hex {
        b"0123456789ABCDEF"
    } else {
        b"0123456789abcdef"
    };
    let mut out = String::with_capacity(bytes.len() * 3);
    for &value in bytes {
        if value.is_ascii_alphanumeric() || (value < 0x80 && unreserved.as_bytes().contains(&value)) {
            out.push(char::from(value));
        } else {
            out.push('%');
            out.push(char::from(digits[usize::from(value >> 4)]));
            out.push(char::from(digits[usize::from(value & 0xF)]));
        }
    }
    out
}

/// Reverses [`encode`]: "%xx" becomes one byte, any other character its low byte. Never fails.
#[must_use]
pub fn decode(text: &str) -> Vec<u8> {
    let units: Vec<u16> = text.encode_utf16().collect();
    let mut bytes = Vec::with_capacity(units.len());
    let mut i = 0;
    while i < units.len() {
        if units[i] == u16::from(b'%') && i + 2 < units.len() {
            if let (Some(high), Some(low)) = (hex_value(units[i + 1]), hex_value(units[i + 2])) {
                bytes.push(high << 4 | low);
                i += 3;
                continue;
            }
        }
        #[allow(clippy::cast_possible_truncation)]
        bytes.push(units[i] as u8);
        i += 1;
    }
    bytes
}

fn hex_value(unit: u16) -> Option<u8> {
    let byte = u8::try_from(unit).ok()?;
    char::from(byte).to_digit(16).and_then(|v| u8::try_from(v).ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;

    #[rstest]
    #[case("abc", &[97, 98, 99])]
    #[case("%41%62", &[0x41, 0x62])]
    #[case("100%", &[49, 48, 48, 37])]
    #[case("%zz", &[37, 122, 122])]
    #[case("a%4", &[97, 37, 52])]
    fn decodes(#[case] text: &str, #[case] expected: &[u8]) {
        assert_eq!(decode(text), expected);
    }

    #[test]
    fn encodes_with_the_requested_case_and_unreserved_characters() {
        let bytes = [0x00, 0x41, 0xFF, 0x2D, 0x7A, 0x80];
        assert_eq!(encode(&bytes, true, ""), "%00A%FF%2Dz%80");
        assert_eq!(encode(&bytes, false, "-"), "%00A%ff-z%80");
    }

    #[test]
    fn non_ascii_bytes_are_always_escaped() {
        assert_eq!(encode(&[0xE9], true, "\u{e9}"), "%E9");
    }

    #[test]
    fn decode_truncates_wide_characters() {
        assert_eq!(decode("\u{0141}"), vec![0x41]);
    }
}
