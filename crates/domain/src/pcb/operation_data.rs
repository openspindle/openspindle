//! The source and recipe a PCB operation keeps.

use openspindle_machine_contract::Invalid;
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

use super::operation_settings::{operation_kind, operation_kind_label};
use crate::file_link::FileLink;
use crate::primitives::check;
use openspindle_nc::numbers::number_text;

/// The data's schema version: always 1.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SchemaVersion1;

impl Serialize for SchemaVersion1 {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_u8(1)
    }
}

impl<'de> Deserialize<'de> for SchemaVersion1 {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let version = f64::deserialize(deserializer)?;
        if version == 1.0 { Ok(Self) } else { Err(D::Error::custom("Invalid input: expected 1")) }
    }
}

/// A PCB operation's file: its name, contents and role.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PcbFile {
    pub name: String,
    pub content: String,
    pub role: String,
    /// Where it was loaded from, to update it from there; absent for a file not on disk.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<FileLink>,
}

/// An operation's parameter values by id, each a string or a boolean (`validate` checks), in the
/// order they were set.
pub type Values = serde_json::Map<String, Value>;

/// The source and recipe kept by a PCB operation, including its last generated recipe.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PCBOperationData {
    pub schema_version: SchemaVersion1,
    pub file: PcbFile,
    pub values: Values,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generated_values: Option<Values>,
    pub tool_id: String,
    pub preset_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generation_error: Option<String>,
}

fn validate_values(values: &Values) -> Result<(), Invalid> {
    check(
        values.values().all(|value| value.is_string() || value.is_boolean()),
        "Invalid input: expected string or boolean",
    )
}

impl PCBOperationData {
    /// The schema's checks beyond the shape serde reads: values are strings or booleans. The
    /// message stands in for zod's own.
    pub fn validate(&self) -> Result<(), Invalid> {
        self.file.link.as_ref().map_or(Ok(()), FileLink::validate)?;
        validate_values(&self.values)?;
        self.generated_values.as_ref().map_or(Ok(()), validate_values)
    }
}

pub const OPERATION_DATA_BYTES: usize = 8 * 1024 * 1024;

/// Reads the PCB source data saved with an operation.
pub fn read_data(data: &Value) -> Option<PCBOperationData> {
    let data = PCBOperationData::deserialize(data).ok()?;
    data.validate().is_ok().then_some(data)
}

pub fn new_data(name: &str, content: &str, link: Option<FileLink>, role: &str) -> PCBOperationData {
    PCBOperationData {
        schema_version: SchemaVersion1,
        file: PcbFile { name: name.to_owned(), content: content.to_owned(), role: role.to_owned(), link },
        values: Values::new(),
        generated_values: None,
        tool_id: String::new(),
        preset_id: String::new(),
        generation_error: None,
    }
}

/// UTF-8 size of data as the app measures it. serde_json writes a whole float with a `.0` that
/// JSON.stringify leaves out.
pub fn data_bytes(json: &impl Serialize) -> usize {
    serde_json::to_vec(json).map_or(usize::MAX, |bytes| bytes.len())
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

/// The file and what the operation is, such as "board.drl · Mill drill".
pub fn operation_name(data: &PCBOperationData) -> String {
    let name = format!("{} · {}", data.file.name, operation_kind_label(&operation_kind(data)));
    utf16_prefix(&name, 180).to_owned()
}

/// A string as JSON.stringify writes it.
fn json_string(text: &str) -> String {
    serde_json::to_string(text).unwrap_or_else(|_| "\"\"".to_owned())
}

/// JSON with sorted keys, so equal data always gives the same text. Numbers are written as
/// `number_text` writes them.
pub fn stable_json(value: &Value) -> String {
    match value {
        Value::Array(items) => format!("[{}]", items.iter().map(stable_json).collect::<Vec<_>>().join(",")),
        Value::Object(object) => {
            let mut entries: Vec<(&String, &Value)> = object.iter().collect();
            // By UTF-16 code units.
            entries.sort_by(|(a, _), (b, _)| a.encode_utf16().cmp(b.encode_utf16()));
            let entries: Vec<String> = entries
                .iter()
                .map(|(key, value)| format!("{}:{}", json_string(key), stable_json(value)))
                .collect();
            format!("{{{}}}", entries.join(","))
        }
        Value::Number(number) => number_text(number.as_f64().unwrap_or(f64::NAN)),
        Value::String(text) => json_string(text),
        Value::Bool(flag) => flag.to_string(),
        Value::Null => "null".to_owned(),
    }
}
