//! JSON as UTF-8, then base64, with the byte length and Adler-32 checksum of the UTF-8: how
//! OpenSpindle files embed application data in text. Adler-32 detects
//! accidental corruption; it is not a signature.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::json::stringify;

/// Embedded JSON: its base64 text, the UTF-8 byte length and checksum.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Base64Json {
    pub base64: String,
    pub bytes: usize,
    /// Eight lowercase hexadecimal digits.
    pub checksum: String,
}

/// The Adler-32 checksum of `bytes`, as eight lowercase hexadecimal digits.
pub fn adler32(bytes: &[u8]) -> String {
    let mut a: u32 = 1;
    let mut b: u32 = 0;
    for byte in bytes {
        a = (a + u32::from(*byte)) % 65521;
        b = (b + a) % 65521;
    }
    format!("{:08x}", (b << 16) | a)
}

/// `btoa` of the bytes as a binary string: standard base64 with padding.
pub fn to_base64(bytes: &[u8]) -> String {
    STANDARD.encode(bytes)
}

/// The base64 alphabet's value of a character.
fn sextet(byte: u8) -> Option<u32> {
    match byte {
        b'A'..=b'Z' => Some(u32::from(byte - b'A')),
        b'a'..=b'z' => Some(u32::from(byte - b'a') + 26),
        b'0'..=b'9' => Some(u32::from(byte - b'0') + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

/// `atob`, as bytes: the forgiving base64 decode of the web platform, which skips ASCII
/// whitespace, takes the padding as optional and ignores the bits left over. Fails on text
/// that is not base64.
pub fn from_base64(text: &str) -> Result<Vec<u8>, String> {
    const INVALID: &str = "The string to be decoded is not correctly encoded.";
    let mut data: Vec<u8> =
        text.bytes().filter(|byte| !matches!(byte, b'\t' | b'\n' | 0x0c | b'\r' | b' ')).collect();
    if data.len().is_multiple_of(4) {
        for _ in 0..2 {
            if data.last() == Some(&b'=') {
                data.pop();
            }
        }
    }
    if data.len() % 4 == 1 {
        return Err(INVALID.to_owned());
    }
    let mut bytes = Vec::with_capacity(data.len() / 4 * 3 + 2);
    let mut buffer: u32 = 0;
    let mut bits = 0;
    for byte in data {
        let Some(value) = sextet(byte) else { return Err(INVALID.to_owned()) };
        buffer = (buffer << 6) | value;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            bytes.push(((buffer >> bits) & 0xff) as u8);
        }
    }
    Ok(bytes)
}

/// Embeds a JSON value; fails with `too_large` when its UTF-8 JSON exceeds `max_bytes`, before
/// encoding it.
pub fn encode_base64_json(value: &Value, max_bytes: usize, too_large: &str) -> Result<Base64Json, String> {
    let json = stringify(value);
    let bytes = json.as_bytes();
    if bytes.len() > max_bytes {
        return Err(too_large.to_owned());
    }
    Ok(Base64Json { base64: to_base64(bytes), bytes: bytes.len(), checksum: adler32(bytes) })
}

/// The embedded value; fails unless the text, length, checksum and UTF-8 all match.
pub fn decode_base64_json(encoded: &Base64Json) -> Result<Value, String> {
    if encoded.base64.encode_utf16().count() != encoded.bytes.div_ceil(3) * 4 {
        return Err("The embedded data has the wrong length.".to_owned());
    }
    let bytes = from_base64(&encoded.base64)?;
    if bytes.len() != encoded.bytes || adler32(&bytes) != encoded.checksum {
        return Err("The embedded data failed its integrity check.".to_owned());
    }
    let text = String::from_utf8(bytes).map_err(|error| error.to_string())?;
    // TextDecoder drops a leading byte order mark.
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    serde_json::from_str(text).map_err(|error| error.to_string())
}
