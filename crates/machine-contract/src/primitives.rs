//! Values every part of the contract shares.

use crate::{Invalid, check};

/// Machine coordinates and heights are bounded to ±10 m.
pub const COORDINATE_LIMIT: f64 = 10_000.0;

/// Whether the text holds an ASCII control character.
pub fn has_control_character(text: &str) -> bool {
    text.chars().any(|character| (character as u32) < 32 || character as u32 == 127)
}

/// The text's UTF-8 bytes: byte limits on stored and exchanged text all use this measure.
pub fn utf8_byte_length(text: &str) -> usize {
    text.len()
}

/// The text's length as the page's `string.length` counts it, in UTF-16 code units.
pub fn utf16_length(text: &str) -> usize {
    text.encode_utf16().count()
}

/// Private, loopback or link-local IPv4 in dotted-decimal form without leading zeros.
pub fn is_local_ipv4(value: &str) -> bool {
    let parts: Vec<&str> = value.split('.').collect();
    let well_formed = parts.len() == 4
        && parts.iter().all(|part| {
            !part.is_empty()
                && part.len() <= 3
                && part.bytes().all(|byte| byte.is_ascii_digit())
                && (*part == "0" || !part.starts_with('0'))
                && part.parse::<u16>().is_ok_and(|number| number <= 255)
        });
    if !well_formed {
        return false;
    }
    let number = |index: usize| parts[index].parse::<u16>().unwrap_or(0);
    let (a, b) = (number(0), number(1));
    a == 10
        || a == 127
        || (a == 192 && b == 168)
        || (a == 172 && (16..=31).contains(&b))
        || (a == 169 && b == 254)
}

pub fn validate_local_ipv4(value: &str) -> Result<(), Invalid> {
    check(is_local_ipv4(value), "Use a private, link-local, or loopback IPv4 address.")
}

pub fn validate_port(port: f64) -> Result<(), Invalid> {
    check(port.fract() == 0.0 && (1.0..=65535.0).contains(&port), "Enter a port from 1 to 65535.")
}

/// `DisplayNameSchema`: trimmed, 1 to 128 characters, without control characters.
pub fn validate_display_name(name: &str) -> Result<(), Invalid> {
    let trimmed = name.trim();
    check(!trimmed.is_empty(), "Enter a name.")?;
    check(utf16_length(trimmed) <= 128, "Use at most 128 characters.")?;
    check(!has_control_character(trimmed), "Remove control characters.")
}

/// Fits any label to a display name: control characters become spaces, then truncate.
pub fn to_display_name(label: &str, fallback: &str) -> String {
    let mut result = String::new();
    let mut length = 0;
    for character in label.chars() {
        let next = if has_control_character(&character.to_string()) { ' ' } else { character };
        if length + next.len_utf16() > 128 {
            break;
        }
        length += next.len_utf16();
        result.push(next);
    }
    let trimmed = result.trim();
    if trimmed.is_empty() { fallback.to_owned() } else { trimmed.to_owned() }
}

/// zod's `z.uuid()`: 8-4-4-4-12 hex digits, an RFC 9562 version and variant.
pub fn is_uuid(value: &str) -> bool {
    let groups: Vec<&str> = value.split('-').collect();
    groups.len() == 5
        && groups.iter().zip([8, 4, 4, 4, 12]).all(|(group, length)| {
            group.len() == length && group.bytes().all(|byte| byte.is_ascii_hexdigit())
        })
        && matches!(groups[2].as_bytes()[0], b'1'..=b'8')
        && matches!(groups[3].as_bytes()[0].to_ascii_lowercase(), b'8' | b'9' | b'a' | b'b')
}

/// A coordinate within ±10 m.
pub fn is_coordinate(value: f64) -> bool {
    value.is_finite() && value.abs() <= COORDINATE_LIMIT
}
