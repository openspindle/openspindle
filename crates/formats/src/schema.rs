//! Reading a JSON value as a serde type, and the shape of the issues a failed read or a
//! validation reports. Unknown keys and values of the wrong shape are refused, never
//! dropped or repaired.

use std::fmt;

use serde::de::DeserializeOwned;
use serde_json::Value;

/// One step of a path into JSON data: an object key or an array index.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum PathKey {
    Key(String),
    Index(usize),
}

impl PathKey {
    pub fn key(key: &str) -> Self {
        Self::Key(key.to_owned())
    }
}

impl fmt::Display for PathKey {
    /// The key, or the index's digits.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Key(key) => formatter.write_str(key),
            Self::Index(index) => write!(formatter, "{index}"),
        }
    }
}

/// Where a value sits in JSON data: the object keys and array indices that lead to it.
pub type ValuePath = Vec<PathKey>;

/// One of a schema's issues: what is wrong, and where.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchemaIssue {
    pub message: String,
    pub path: ValuePath,
}

impl SchemaIssue {
    pub fn new(message: impl Into<String>, path: ValuePath) -> Self {
        Self { message: message.into(), path }
    }
}

/// Why a value was not read or is not valid: every issue, and where it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchemaError {
    pub issues: Vec<SchemaIssue>,
}

impl SchemaError {
    pub fn new(message: impl Into<String>, path: ValuePath) -> Self {
        Self { issues: vec![SchemaIssue::new(message, path)] }
    }
}

impl fmt::Display for SchemaError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&prettify_error(self))
    }
}

/// `setups[0].name`, keys that are no identifiers quoted in brackets.
fn dot_path(path: &[PathKey]) -> String {
    let mut text = String::new();
    for segment in path {
        match segment {
            PathKey::Index(index) => text.push_str(&format!("[{index}]")),
            PathKey::Key(key)
                if key.chars().any(|c| !(c.is_ascii_alphanumeric() || c == '_' || c == '$')) =>
            {
                let mut quoted = String::new();
                crate::json::write_string(key, &mut quoted);
                text.push_str(&format!("[{quoted}]"));
            }
            PathKey::Key(key) => {
                if !text.is_empty() {
                    text.push('.');
                }
                text.push_str(key);
            }
        }
    }
    text
}

/// Each issue's message, and where it is, the shallowest first.
fn prettify_error(error: &SchemaError) -> String {
    let mut issues: Vec<&SchemaIssue> = error.issues.iter().collect();
    issues.sort_by_key(|issue| issue.path.len());
    let mut lines = Vec::new();
    for issue in issues {
        lines.push(format!("✖ {}", issue.message));
        if !issue.path.is_empty() {
            lines.push(format!("  → at {}", dot_path(&issue.path)));
        }
    }
    lines.join("\n")
}

/// Reads a serde type from a JSON value. A key the type does not name (`deny_unknown_fields`) or a
/// value of the wrong shape fails with serde's message at its path.
pub fn read_value<T: DeserializeOwned>(value: &Value) -> Result<T, SchemaError> {
    serde_path_to_error::deserialize(value).map_err(|error| {
        let path = error
            .path()
            .iter()
            .map(|segment| match segment {
                serde_path_to_error::Segment::Seq { index } => PathKey::Index(*index),
                serde_path_to_error::Segment::Map { key } => PathKey::Key(key.clone()),
                serde_path_to_error::Segment::Enum { variant } => PathKey::Key(variant.clone()),
                serde_path_to_error::Segment::Unknown => PathKey::Key("?".to_owned()),
            })
            .collect();
        SchemaError::new(error.into_inner().to_string(), path)
    })
}
