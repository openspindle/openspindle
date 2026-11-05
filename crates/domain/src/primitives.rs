//! Values every part of the domain shares: bounded names, coordinates and tool
//! numbers and message helpers, on the number texts of `openspindle_nc::numbers`.
//!
//! zod's `TextSchema`, `EntityIdSchema`, `CoordinateSchema`, `Point3Schema` and
//! `ToolNumberSchema` are the `validate_*` functions here, which other types' `validate` call.
//! `Result`/`ok`/`fail` are Rust's `Result`.

use openspindle_machine_contract::Invalid;
use openspindle_machine_contract::primitives::{has_control_character, utf16_length};
use openspindle_nc::block::is_space;
use openspindle_nc::numbers::{fixed, number_text, parse_number, trim_space};
use serde::{Deserialize, Deserializer};

/// Setup and machine coordinates are bounded to ±10 m, defined once in the machine contract.
pub use openspindle_machine_contract::primitives::COORDINATE_LIMIT;
pub use openspindle_nc::gcode::Point3;

/// Millimetres to three decimals, as fields show them, without float noise or −0.
pub fn to_micrometre(value: f64) -> f64 {
    parse_number(&fixed(value, 3)) + 0.0
}

/// The length limit of user-visible names.
pub const TEXT_LIMIT: usize = 200;

/// Whether a character is an ASCII control character.
fn is_control(character: char) -> bool {
    (character as u32) < 32 || character as u32 == 127
}

/// The text up to `limit` UTF-16 units, as `slice(0, limit)` takes it; a character the limit
/// would split is left out.
fn utf16_prefix(text: &str, limit: usize) -> &str {
    let mut length = 0;
    for (index, character) in text.char_indices() {
        length += character.len_utf16();
        if length > limit {
            return &text[..index];
        }
    }
    text
}

/// A name as typed or pasted: control characters (tabs, line breaks) become spaces, and it is
/// trimmed to the name limit. Empty when nothing printable remains.
pub fn normalize_text(value: &str) -> String {
    let text: String =
        value.chars().map(|character| if is_control(character) { ' ' } else { character }).collect();
    utf16_prefix(trim_space(&text), TEXT_LIMIT).trim_end_matches(is_space).to_owned()
}

/// None when the check passes, otherwise the reason it does not. The issue path is not tracked.
pub fn schema_issue(checked: Result<(), Invalid>) -> Option<String> {
    checked.err().map(|invalid| invalid.0)
}

/// Fails with `message` unless `ok`.
pub(crate) fn check(ok: bool, message: &str) -> Result<(), Invalid> {
    if ok { Ok(()) } else { Err(Invalid::new(message)) }
}

/// zod's `.trim()` on a string field: deserializes it trimmed, as the schema's parse returns it.
/// For `#[serde(deserialize_with = "crate::primitives::trimmed")]`.
pub fn trimmed<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    let text = String::deserialize(deserializer)?;
    let trim = trim_space(&text);
    Ok(if trim.len() == text.len() { text } else { trim.to_owned() })
}

/// `TextSchema`: user-visible names and identifiers, 1–200 characters once trimmed, without
/// control characters. The length messages stand in for zod's own.
pub fn validate_text(text: &str) -> Result<(), Invalid> {
    let text = trim_space(text);
    check(!text.is_empty(), "Enter a name.")?;
    check(utf16_length(text) <= TEXT_LIMIT, "Use at most 200 characters.")?;
    check(!has_control_character(text), "Remove control characters.")
}

/// `EntityIdSchema`: 1–200 characters without control characters. The length message stands in
/// for zod's own.
pub fn validate_entity_id(text: &str) -> Result<(), Invalid> {
    check(!text.is_empty() && utf16_length(text) <= 200, "Use an identifier of 1 to 200 characters.")?;
    check(!has_control_character(text), "Invalid identifier.")
}

/// `CoordinateSchema`: a finite number within ±10 m. The message stands in for zod's own.
pub fn validate_coordinate(value: f64) -> Result<(), Invalid> {
    check(value.is_finite() && value.abs() <= COORDINATE_LIMIT, "Use a coordinate within ±10000 mm.")
}

/// `Point3Schema`: three coordinates.
pub fn validate_point3(point: &Point3) -> Result<(), Invalid> {
    point.iter().try_for_each(|value| validate_coordinate(*value))
}

/// The highest NC tool number.
pub const TOOL_NUMBER_LIMIT: i64 = 999_999;

/// `ToolNumberSchema`: NC tool numbers, from 0 (the probe slot) to 999999. The message stands in
/// for zod's own.
pub fn validate_tool_number(number: i64) -> Result<(), Invalid> {
    check((0..=TOOL_NUMBER_LIMIT).contains(&number), "Use a tool number from 0 to 999999.")
}

/// A tool table number in a message: T3, or the program's tool (NC that selects none).
pub fn tool_number_text(number: Option<i64>) -> String {
    match number {
        None => "the program's tool".to_owned(),
        Some(number) => format!("T{number}"),
    }
}

/// Starts a message with a word that may be lower case.
pub fn capitalize(text: &str) -> String {
    let mut characters = text.chars();
    match characters.next() {
        Some(first) => first.to_uppercase().chain(characters).collect(),
        None => String::new(),
    }
}

/// "1 file", "3 files": a count with a noun that takes a plain "s".
pub fn plural(count: usize, noun: &str) -> String {
    format!("{count} {noun}{}", if count == 1 { "" } else { "s" })
}

/// "812 bytes", "34 KB", "2.1 MB".
pub fn format_bytes(bytes: u64) -> String {
    let value = bytes as f64;
    if bytes < 1024 {
        format!("{bytes} bytes")
    } else if bytes < 1024 * 1024 {
        format!("{} KB", number_text((value / 1024.0).round()))
    } else {
        format!("{} MB", fixed(value / 1024.0 / 1024.0, 1))
    }
}

/// A new random identifier (`crypto.randomUUID()`).
pub fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}
