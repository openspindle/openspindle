//! Setup and editable operations embedded as leading comments of an exported NC file

use openspindle_domain::models::composition::{Assembly, Model};
use openspindle_domain::operations::operation::Operation;
use openspindle_domain::primitives::validate_text;
use openspindle_domain::setup::setup::{Group, SetupTool};
use openspindle_machine_contract::Invalid;
use openspindle_machine_contract::assists::SetupAssists;
use openspindle_nc::numbers::trim_space;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use crate::base64_json::{Base64Json, adler32, decode_base64_json, encode_base64_json};
use crate::schema::{PathKey, SchemaError, SchemaIssue, ValuePath, read_value};

const MAX_ENVELOPE_BYTES: usize = 32 * 1024 * 1024;
const PREFIX: &str = ";@OPENSPINDLE|";
const DATA: &str = ";@OPENSPINDLE|DATA|";
const END: &str = ";@OPENSPINDLE|END";

/// Whether NC text begins as an exported setup does, with its setup in leading comments.
pub fn carries_setup(source: &str) -> bool {
    source.starts_with(PREFIX)
}

/// The envelope version exports write, and the only one imports read.
pub const SETUP_ENVELOPE_VERSION: i64 = 35;

/// A setup's name as `setup_name` reads it: empty, or text, trimmed. Blank text stays as it
/// is, which is not a name.
fn setup_name<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    let name = String::deserialize(deserializer)?;
    let text = trim_space(&name);
    Ok(if text.is_empty() { name } else { text.to_owned() })
}

/// The exported setup: everything needed to restore editable operations exactly.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetupEnvelope {
    /// Always `PLATE_ENVELOPE_VERSION`.
    pub schema_version: i64,
    #[serde(deserialize_with = "setup_name")]
    pub name: String,
    /// Its setup: the occurrences of models on its machine.
    pub assembly: Assembly,
    pub assists: SetupAssists,
    /// The models its occurrences are of besides the machine definitions', as its project had them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<Model>,
    pub tools: Vec<SetupTool>,
    pub operations: Vec<Operation>,
    pub groups: Vec<Group>,
    /// Checksum of the NC body; a mismatch means the body was edited after export.
    pub body_checksum: String,
}

fn key(name: &str) -> ValuePath {
    vec![PathKey::key(name)]
}

fn checked(issues: &mut Vec<SchemaIssue>, path: ValuePath, result: Result<(), Invalid>) {
    if let Err(invalid) = result {
        issues.push(SchemaIssue::new(invalid.0, path));
    }
}

/// An array field's checks: at most `max` items, each valid.
fn checked_items<T>(
    issues: &mut Vec<SchemaIssue>,
    name: &str,
    items: &[T],
    max: usize,
    validate: impl Fn(&T) -> Result<(), Invalid>,
) {
    if items.len() > max {
        issues.push(SchemaIssue::new(format!("Too big: expected array to have <={max} items"), key(name)));
    }
    for (index, item) in items.iter().enumerate() {
        checked(issues, vec![PathKey::key(name), PathKey::Index(index)], validate(item));
    }
}

/// `^[a-f0-9]{8}$`.
fn is_checksum(text: &str) -> bool {
    text.len() == 8 && text.bytes().all(|byte| matches!(byte, b'a'..=b'f' | b'0'..=b'9'))
}

impl SetupEnvelope {
    /// The schema's checks on a read envelope, each where it is. A name that is not empty is
    /// checked as text (zod reports the union's own "Invalid input").
    pub fn issues(&self) -> Vec<SchemaIssue> {
        let mut issues = Vec::new();
        if self.schema_version != SETUP_ENVELOPE_VERSION {
            issues.push(SchemaIssue::new(
                format!("Invalid input: expected {SETUP_ENVELOPE_VERSION}"),
                key("schemaVersion"),
            ));
        }
        if !self.name.is_empty() {
            checked(&mut issues, key("name"), validate_text(&self.name));
        }
        checked(&mut issues, key("setup"), self.assembly.validate());
        checked_items(&mut issues, "models", &self.models, 128, Model::validate);
        checked_items(&mut issues, "tools", &self.tools, 100, SetupTool::validate);
        checked_items(&mut issues, "operations", &self.operations, 100, Operation::validate);
        checked_items(&mut issues, "groups", &self.groups, 500, Group::validate);
        if !is_checksum(&self.body_checksum) {
            issues.push(SchemaIssue::new(
                "Invalid string: must match pattern /^[a-f0-9]{8}$/",
                key("bodyChecksum"),
            ));
        }
        issues
    }

    pub fn validate(&self) -> Result<(), Invalid> {
        match self.issues().into_iter().next() {
            Some(issue) => Err(Invalid::new(issue.message)),
            None => Ok(()),
        }
    }

    /// `SetupEnvelopeSchema.safeParse`: reads and checks an envelope's payload.
    pub fn parse(value: &Value) -> Result<SetupEnvelope, SchemaError> {
        let envelope: SetupEnvelope = read_value(value)?;
        let issues = envelope.issues();
        if issues.is_empty() { Ok(envelope) } else { Err(SchemaError { issues }) }
    }
}

/// What reading an NC file's leading comments finds: no envelope, with all of it the body, or
/// an envelope's version and payload, and the body after it.
#[derive(Debug, Clone, PartialEq)]
pub enum EnvelopeRead<'a> {
    Plain { body: &'a str },
    Carried { version: f64, payload: Value, body: &'a str },
}

impl<'a> EnvelopeRead<'a> {
    /// The NC after the envelope, byte for byte; all of it without one.
    pub fn body(&self) -> &'a str {
        match self {
            Self::Plain { body } | Self::Carried { body, .. } => body,
        }
    }
}

/// `text.replace(/\r$/, "")`.
fn without_cr(text: &str) -> &str {
    text.strip_suffix('\r').unwrap_or(text)
}

/// The header's version, byte length and checksum, where it is exactly
/// `;@OPENSPINDLE|BEGIN|v=N|encoding=base64-json|bytes=N|checksum=xxxxxxxx`.
fn header_of(header: &str) -> Option<(&str, &str, &str)> {
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    let rest = header.strip_prefix(";@OPENSPINDLE|BEGIN|v=")?;
    let (version, rest) = rest.split_once("|encoding=base64-json|bytes=")?;
    let (bytes, checksum) = rest.split_once("|checksum=")?;
    (digits(version) && digits(bytes) && is_checksum(checksum)).then_some((version, bytes, checksum))
}

/// `Number` of a string of decimal digits.
fn digits_number(text: &str) -> f64 {
    text.parse().unwrap_or(f64::INFINITY)
}

/// Whether a data line's text is `^[A-Za-z0-9+/=]{1,120}$`.
fn is_data(text: &str) -> bool {
    (1..=120).contains(&text.len())
        && text.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/' | b'='))
}

/// Reads our exact leading comment block; any other text is the body, byte for byte.
pub fn read_envelope(source: &str) -> Result<EnvelopeRead<'_>, String> {
    if !carries_setup(source) {
        return Ok(EnvelopeRead::Plain { body: source });
    }
    let first_end = source.find('\n');
    let header = without_cr(first_end.map_or(source, |end| &source[..end]));
    let Some((version, bytes, checksum)) =
        header_of(header).filter(|(_, bytes, _)| digits_number(bytes) <= MAX_ENVELOPE_BYTES as f64)
    else {
        return Err("Unsupported or invalid OpenSpindle setup definition.".to_owned());
    };
    let mut encoded = String::new();
    let mut complete = false;
    let mut cursor = first_end.map_or(source.len(), |end| end + 1);
    // A file that ends before END leaves the loop with the definition incomplete.
    if first_end.is_some() {
        while cursor < source.len() {
            let end = source[cursor..].find('\n').map(|offset| cursor + offset);
            let line = without_cr(&source[cursor..end.unwrap_or(source.len())]);
            cursor = end.map_or(source.len(), |end| end + 1);
            if line == END {
                complete = true;
                break;
            }
            let data = line.strip_prefix(DATA).filter(|data| is_data(data));
            let Some(data) = data else {
                return Err("Invalid OpenSpindle setup data.".to_owned());
            };
            encoded.push_str(data);
            if encoded.len() > MAX_ENVELOPE_BYTES.div_ceil(3) * 4 {
                return Err("OpenSpindle setup data exceeds its limit.".to_owned());
            }
        }
    }
    if !complete {
        return Err("Incomplete OpenSpindle setup definition.".to_owned());
    }
    let byte_length =
        bytes.parse::<usize>().map_err(|_| "OpenSpindle setup data is corrupted.".to_owned())?;
    let payload = decode_base64_json(&Base64Json {
        base64: encoded,
        bytes: byte_length,
        checksum: checksum.to_owned(),
    })
    .map_err(|_| "OpenSpindle setup data is corrupted.".to_owned())?;
    Ok(EnvelopeRead::Carried { version: digits_number(version), payload, body: &source[cursor..] })
}

/// Prefixes a body with an envelope; the body itself is never changed.
pub fn write_envelope(body: &str, version: i64, payload: &Value) -> Result<String, String> {
    let encoded = encode_base64_json(
        payload,
        MAX_ENVELOPE_BYTES,
        "Setup settings and editable operations exceed the 32 MiB limit.",
    )?;
    let newline = if body.contains("\r\n") { "\r\n" } else { "\n" };
    let mut lines = vec![format!(
        ";@OPENSPINDLE|BEGIN|v={version}|encoding=base64-json|bytes={}|checksum={}",
        encoded.bytes, encoded.checksum
    )];
    // Base64 is ASCII: 120 bytes are 120 characters.
    for chunk in encoded.base64.as_bytes().chunks(120) {
        lines.push(format!("{DATA}{}", String::from_utf8_lossy(chunk)));
    }
    lines.push(END.to_owned());
    Ok(lines.join(newline) + newline + body)
}

/// The checksum of an NC body (`adler32` of its UTF-8).
pub fn body_checksum(body: &str) -> String {
    adler32(body.as_bytes())
}
