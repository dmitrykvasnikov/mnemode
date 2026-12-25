use crate::Error;
use caseless::Caseless;
use sha2::{Digest, Sha256};
use unicode_normalization::UnicodeNormalization;

/// Location within a reviewed header. Sequence positions are zero-based.
#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ReferenceField {
    Related { index: usize },
    Property { name: String, index: Option<usize> },
}

pub(crate) fn valid_short_id(id: &str) -> bool {
    id.len() == 8
        && id.as_bytes()[0].is_ascii_lowercase()
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && id.bytes().any(|b| b.is_ascii_digit())
}

pub(crate) fn valid_library_id(id: &str) -> bool {
    id.len() == 32 && lower_hex(id)
}

pub(crate) fn valid_digest(id: &str) -> bool {
    id.len() == 64 && lower_hex(id)
}

fn lower_hex(id: &str) -> bool {
    id.bytes()
        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub(crate) fn random_hex_id() -> Result<String, Error> {
    let mut bytes = [0; 16];
    random(&mut bytes)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

pub(crate) fn allocate_short_id(mut taken: impl FnMut(&str) -> bool) -> Result<String, Error> {
    allocate_id::<8>(|id| !valid_short_id(id) || taken(id))
}

pub(crate) fn allocate_anchor(taken: impl FnMut(&str) -> bool) -> Result<String, Error> {
    allocate_id::<4>(taken)
}

fn allocate_id<const N: usize>(mut taken: impl FnMut(&str) -> bool) -> Result<String, Error> {
    const ALPHABET: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";
    for _ in 0..128 {
        let mut bytes = [0; N];
        random(&mut bytes)?;
        // 234 and 252 are multiples of the respective alphabet lengths.
        if bytes[0] >= 234 || bytes[1..].iter().any(|b| *b >= 252) {
            continue;
        }
        let id: String = bytes
            .iter()
            .enumerate()
            .map(|(i, b)| ALPHABET[usize::from(*b) % if i == 0 { 26 } else { 36 }] as char)
            .collect();
        if !taken(&id) {
            return Ok(id);
        }
    }
    Err(Error::invalid(None, "could not allocate an unused ID"))
}

fn random(bytes: &mut [u8]) -> Result<(), Error> {
    getrandom::fill(bytes)
        .map_err(|error| Error::invalid(None, format!("system randomness unavailable: {error}")))
}

pub(crate) fn digest(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

pub(crate) fn checksum(bytes: &[u8]) -> String {
    hex_digest(&digest(bytes))
}

pub(crate) fn hex_digest(bytes: &[u8; 32]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut result = String::with_capacity(64);
    for &byte in bytes {
        result.push(char::from(HEX[usize::from(byte >> 4)]));
        result.push(char::from(HEX[usize::from(byte & 0x0f)]));
    }
    result
}

pub(crate) fn name_key(name: &str) -> Result<String, &'static str> {
    if name.contains(['\n', '\r', '\u{0085}', '\u{2028}', '\u{2029}', '\0']) {
        return Err("names must occupy one line and contain no NUL");
    }
    let key: String = name.trim().nfc().default_case_fold().nfc().collect();
    if key.is_empty() {
        return Err("names must contain a non-whitespace character");
    }
    Ok(key)
}

pub(crate) fn slug(title: &str) -> String {
    let mut slug = String::new();
    let mut separated = false;
    for ch in title.to_lowercase().chars() {
        if !ch.is_alphanumeric() {
            separated = !slug.is_empty();
            continue;
        }
        if slug.len() + usize::from(separated) + ch.len_utf8() > 80 {
            break;
        }
        if separated {
            slug.push('-');
            separated = false;
        }
        slug.push(ch);
    }
    if slug.is_empty() { "note".into() } else { slug }
}
