//! JSON as saved documents hold it, and JSON text in the one form saved files have.
//!
//! `serde_json::Map` keeps insertion order (the workspace enables `preserve_order`), so a map
//! holds its keys in the order they were added. The saved form lists array-index keys ("0",
//! "17") first, in ascending order, then the others in that order, and writes numbers as
//! `number_text` does (`1`, not `1.0`). `stringify` writes such values.

use openspindle_nc::numbers::number_text;
use serde::Serialize;
use serde_json::Value;

/// A JSON object as a saved document holds it, before any schema has read it.
pub type JsonObject = serde_json::Map<String, Value>;

/// A key the saved form lists first: an array index, "0" or digits without a leading zero below
/// 2^32 − 1.
fn array_index(key: &str) -> Option<u32> {
    let bytes = key.as_bytes();
    if bytes.is_empty() || bytes.len() > 10 || !bytes.iter().all(u8::is_ascii_digit) {
        return None;
    }
    if bytes.len() > 1 && bytes[0] == b'0' {
        return None;
    }
    key.parse::<u64>().ok().filter(|index| *index < u64::from(u32::MAX)).map(|index| index as u32)
}

/// An object's entries in the saved form's order: array-index keys ascending, then the others in
/// insertion order.
pub fn ordered_entries(map: &JsonObject) -> Vec<(&String, &Value)> {
    let mut indexed: Vec<(u32, (&String, &Value))> = Vec::new();
    let mut named = Vec::with_capacity(map.len());
    for entry in map {
        match array_index(entry.0) {
            Some(index) => indexed.push((index, entry)),
            None => named.push(entry),
        }
    }
    if indexed.is_empty() {
        return named;
    }
    indexed.sort_by_key(|(index, _)| *index);
    indexed.into_iter().map(|(_, entry)| entry).chain(named).collect()
}

/// JSON text without whitespace, keys in `ordered_entries`' order, numbers as `number_text`
/// writes them and those not finite as `null`.
pub fn stringify(value: &Value) -> String {
    let mut text = String::new();
    write_value(value, &mut text);
    text
}

/// A serializable value as `stringify` writes it, through its JSON value; fails only for maps
/// without text keys.
pub fn to_json<T: Serialize + ?Sized>(value: &T) -> Result<String, String> {
    serde_json::to_value(value).map(|value| stringify(&value)).map_err(|error| error.to_string())
}

/// A JSON number as a double.
pub(crate) fn number_of(number: &serde_json::Number) -> f64 {
    number.as_f64().unwrap_or(f64::NAN)
}

fn write_value(value: &Value, text: &mut String) {
    match value {
        Value::Null => text.push_str("null"),
        Value::Bool(flag) => text.push_str(if *flag { "true" } else { "false" }),
        Value::Number(number) => {
            let number = number_of(number);
            if number.is_finite() {
                text.push_str(&number_text(number));
            } else {
                text.push_str("null");
            }
        }
        Value::String(string) => write_string(string, text),
        Value::Array(items) => {
            text.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    text.push(',');
                }
                write_value(item, text);
            }
            text.push(']');
        }
        Value::Object(map) => {
            text.push('{');
            for (index, (key, item)) in ordered_entries(map).into_iter().enumerate() {
                if index > 0 {
                    text.push(',');
                }
                write_string(key, text);
                text.push(':');
                write_value(item, text);
            }
            text.push('}');
        }
    }
}

/// A JSON string quoted: `"` and `\` escaped, control characters as `\n`-style escapes
/// or `\u00xx`, everything else as it is.
pub(crate) fn write_string(string: &str, text: &mut String) {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    text.reserve(string.len() + 2);
    text.push('"');
    let mut start = 0;
    for (index, byte) in string.bytes().enumerate() {
        let escape: Option<&str> = match byte {
            b'"' => Some("\\\""),
            b'\\' => Some("\\\\"),
            b'\n' => Some("\\n"),
            b'\r' => Some("\\r"),
            b'\t' => Some("\\t"),
            0x08 => Some("\\b"),
            0x0c => Some("\\f"),
            0..=0x1f => Some(""),
            _ => None,
        };
        let Some(escape) = escape else { continue };
        text.push_str(&string[start..index]);
        if escape.is_empty() {
            text.push_str("\\u00");
            text.push(char::from(HEX[usize::from(byte >> 4)]));
            text.push(char::from(HEX[usize::from(byte & 0xf)]));
        } else {
            text.push_str(escape);
        }
        start = index + 1;
    }
    text.push_str(&string[start..]);
    text.push('"');
}

/// A finite number as a JSON value (`Value::from` makes a non-finite one null, as JSON does).
pub(crate) fn number(value: f64) -> Value {
    Value::from(value)
}
