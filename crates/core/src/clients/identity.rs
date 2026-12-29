//! Peer ids and keys generated from the templates of clients.json.

use rand::{Rng, RngExt};
use sha1::{Digest, Sha1};

use super::profile::ClientProfile;
use crate::percent;

/// The identity a client presents to trackers during one run. Both values are already percent-encoded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientIdentity {
    pub peer_id: String,
    pub key: String,
}

impl ClientIdentity {
    pub fn generate<R: Rng + ?Sized>(profile: &ClientProfile, random: &mut R) -> Result<Self, TemplateError> {
        Ok(Self {
            peer_id: expand(&profile.peer_id_template, random, &profile.unreserved)?,
            key: expand(&profile.key_template, random, &profile.unreserved)?,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("Invalid identity template '{0}'.")]
pub struct TemplateError(pub String);

const ALPHANUMERIC: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
const DIGITS: &[u8] = b"0123456789";
const HEX_DIGITS: &[u8] = b"0123456789ABCDEF";
const URL_SAFE: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz-_.!~*()";
const BASE36: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";

/// Expands templates such as "-UT3320-$alphanumeric:12:false:false": a literal, already escaped prefix
/// followed by "$type:length:urlEncode:upperCase".
pub fn expand<R: Rng + ?Sized>(template: &str, random: &mut R, unreserved: &str) -> Result<String, TemplateError> {
    if template.is_empty() {
        return Ok(String::new());
    }
    let Some(dollar) = template.find('$') else {
        return Ok(template.to_owned());
    };
    let prefix = &template[..dollar];
    let parts: Vec<&str> = template[dollar + 1..].split(':').collect();
    let invalid = || TemplateError(template.to_owned());
    if parts.len() < 4 {
        return Err(invalid());
    }
    let length = parse_length(parts[1]).ok_or_else(invalid)?;
    let url_encode = parse_bool(parts[2]).ok_or_else(invalid)?;
    let upper_case = parse_bool(parts[3]).ok_or_else(invalid)?;
    let generated = generate(parts[0], length, random, prefix);
    if url_encode {
        return Ok(format!(
            "{prefix}{}",
            percent::encode(&generated, upper_case, unreserved)
        ));
    }
    let text: String = generated.iter().map(|&b| char::from(b)).collect();
    Ok(format!(
        "{prefix}{}",
        if upper_case { text.to_uppercase() } else { text }
    ))
}

fn parse_length(text: &str) -> Option<usize> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse::<i32>().ok().and_then(|v| usize::try_from(v).ok())
}

fn parse_bool(text: &str) -> Option<bool> {
    match text.trim().to_ascii_lowercase().as_str() {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    }
}

fn generate<R: Rng + ?Sized>(kind: &str, length: usize, random: &mut R, prefix: &str) -> Vec<u8> {
    match kind {
        "numeric" => pick(DIGITS, length, random),
        "hex" => pick(HEX_DIGITS, length, random),
        "urlsafe" => pick(URL_SAFE, length, random),
        "random" => non_zero_bytes(length, random),
        "anybyte" => (0..length).map(|_| random.random::<u8>()).collect(),
        "transmission" => transmission(length, random),
        "utorrent" => utorrent(length, random, prefix),
        "uint16" => random.random_range(0..65536u32).to_string().into_bytes(),
        "hexrange" => {
            let value = random.random_range(0..i32::MAX);
            format!("{value:0>length$x}").into_bytes()
        }
        _ => pick(ALPHANUMERIC, length, random),
    }
}

/// Random bytes from 1 to 255: real clients never put a NUL in their peer id.
fn non_zero_bytes<R: Rng + ?Sized>(length: usize, random: &mut R) -> Vec<u8> {
    (0..length).map(|_| random.random_range(1..=255u8)).collect()
}

/// Base-36 characters whose values add up to a multiple of 36, like Transmission's tr_peerIdInit.
fn transmission<R: Rng + ?Sized>(length: usize, random: &mut R) -> Vec<u8> {
    if length == 0 {
        return Vec::new();
    }
    let mut chars = Vec::with_capacity(length);
    let mut total = 0usize;
    for _ in 0..length - 1 {
        let value = random.random_range(0..BASE36.len());
        total += value;
        chars.push(BASE36[value]);
    }
    chars.push(BASE36[(BASE36.len() - total % BASE36.len()) % BASE36.len()]);
    chars
}

/// Random bytes followed by the first two bytes of the SHA-1 of everything before them, like uTorrent 3.x.
fn utorrent<R: Rng + ?Sized>(length: usize, random: &mut R, prefix: &str) -> Vec<u8> {
    let mut tail = non_zero_bytes(length.saturating_sub(2), random);
    let mut hasher = Sha1::new();
    hasher.update(percent::decode(prefix));
    hasher.update(&tail);
    let hash = hasher.finalize();
    tail.extend_from_slice(&hash[..length.min(2)]);
    tail
}

fn pick<R: Rng + ?Sized>(alphabet: &[u8], length: usize, random: &mut R) -> Vec<u8> {
    (0..length)
        .map(|_| alphabet[random.random_range(0..alphabet.len())])
        .collect()
}
