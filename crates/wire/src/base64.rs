//! Bytes as text, in the standard Base64 alphabet with padding (RFC 4648, section 4):
//! how a screenshot's PNG travels in a line of JSON.

use serde::{Deserialize, Deserializer, Serializer};

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Bytes as Base64.
pub fn encode(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for group in bytes.chunks(3) {
        let at = |index: usize| group.get(index).copied().map_or(0, u32::from);
        let bits = at(0) << 16 | at(1) << 8 | at(2);
        for place in 0..4 {
            if place <= group.len() {
                let six = (bits >> (18 - 6 * place)) & 0x3f;
                text.push(char::from(ALPHABET[six as usize]));
            } else {
                text.push('=');
            }
        }
    }
    text
}

/// The bytes Base64 text holds, unless it is not Base64 as [`encode`] writes it: in
/// groups of four, padded, with nothing else in it.
pub fn decode(text: &str) -> Option<Vec<u8>> {
    let text = text.as_bytes();
    if !text.len().is_multiple_of(4) {
        return None;
    }
    let mut bytes = Vec::with_capacity(text.len() / 4 * 3);
    let groups = text.chunks(4);
    let last = groups.len().saturating_sub(1);
    for (index, group) in groups.enumerate() {
        let padding = group.iter().rev().take_while(|&&byte| byte == b'=').count();
        if padding > 2 || (padding > 0 && index != last) {
            return None;
        }
        let mut bits = 0u32;
        for &byte in &group[..4 - padding] {
            bits = bits << 6 | u32::from(six(byte)?);
        }
        bits <<= 6 * padding as u32;
        let whole = [(bits >> 16) as u8, (bits >> 8) as u8, bits as u8];
        let kept = 3 - padding;
        // Bits a padded group does not use are written as nothing.
        if whole[kept..].iter().any(|&byte| byte != 0) {
            return None;
        }
        bytes.extend_from_slice(&whole[..kept]);
    }
    Some(bytes)
}

/// Each letter's six bits, and [`NOT_A_LETTER`] for a byte that is not one.
const SIXES: [u8; 256] = {
    let mut sixes = [NOT_A_LETTER; 256];
    let mut at = 0;
    while at < ALPHABET.len() {
        sixes[ALPHABET[at] as usize] = at as u8;
        at += 1;
    }
    sixes
};

const NOT_A_LETTER: u8 = 0xff;

fn six(byte: u8) -> Option<u8> {
    let six = SIXES[usize::from(byte)];
    (six != NOT_A_LETTER).then_some(six)
}

/// Writes bytes as a Base64 string.
pub(crate) fn serialize<S: Serializer>(bytes: &[u8], serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(&encode(bytes))
}

/// Reads bytes from a Base64 string.
pub(crate) fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<u8>, D::Error> {
    let text = String::deserialize(deserializer)?;
    decode(&text).ok_or_else(|| serde::de::Error::custom("not Base64"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rfcs_examples_are_written_and_read() {
        let examples = [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ];
        for (bytes, text) in examples {
            assert_eq!(encode(bytes.as_bytes()), text);
            assert_eq!(decode(text).as_deref(), Some(bytes.as_bytes()));
        }
    }

    #[test]
    fn every_byte_at_every_place_comes_back() {
        let bytes: Vec<u8> = (0..=255).chain((0..=255).rev()).collect();
        for length in 0..bytes.len() {
            let part = &bytes[..length];
            assert_eq!(decode(&encode(part)).as_deref(), Some(part));
        }
    }

    #[test]
    fn what_encode_would_not_write_is_not_read() {
        for text in [
            "Zg",
            "Zg=",
            "Z===",
            "Zm9v=",
            "Zh==",
            "Zm9=",
            "Zm9v Yg==",
            "Zg==Zm9v",
            "Zm-v",
        ] {
            assert_eq!(decode(text), None, "{text}");
        }
    }
}
