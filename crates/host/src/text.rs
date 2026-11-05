//! The text rules the host keeps.

/** The longest name, in UTF-16 code units as the page counts them. */
pub const TEXT_LIMIT: usize = 200;

/// Whether the text holds an ASCII control character (`hasControlCharacter`).
pub fn has_control_character(text: &str) -> bool {
    text.chars().any(|character| (character as u32) < 32 || character as u32 == 127)
}

/// The text's length as the page's `string.length` counts it.
pub fn utf16_length(text: &str) -> usize {
    text.encode_utf16().count()
}

/// The page's `TextSchema`: trimmed, then 1 to 200 characters without control characters.
/// The trimmed text, or None where it is not a name.
pub fn text(value: &str) -> Option<String> {
    let trimmed = value.trim();
    let length = utf16_length(trimmed);
    ((1..=TEXT_LIMIT).contains(&length) && !has_control_character(trimmed)).then(|| trimmed.to_owned())
}

/// `normalizeText`: control characters become spaces, then trimmed to the name limit; empty
/// when nothing printable remains.
pub fn normalize_text(value: &str) -> String {
    let spaced: String = value
        .chars()
        .map(|character| if has_control_character(&character.to_string()) { ' ' } else { character })
        .collect();
    let mut kept = String::new();
    let mut length = 0;
    for character in spaced.trim().chars() {
        length += character.len_utf16();
        if length > TEXT_LIMIT {
            break;
        }
        kept.push(character);
    }
    kept.trim_end().to_owned()
}

/// Lowercase hexadecimal SHA-256, as `/^[a-f0-9]{64}$/` checks it.
pub fn is_sha256_hex(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes).iter().map(|byte| format!("{byte:02x}")).collect()
}
