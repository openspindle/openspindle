//! The tool library file formats: the native library JSON and
//! Autodesk Fusion's JSON. Their zip archives (the native export with its photos and 3D models,
//! Fusion's .tools) are not read here yet.

use std::collections::{HashMap, HashSet};

use openspindle_domain::primitives::plural;
use openspindle_domain::tools::tool::{
    JsonObject, TOOL_COUNT_LIMIT, TOOL_MODEL_BYTES, Tool, ToolSourceFormat, ToolSourceUnit, issue_messages,
    read_tool, unique_id,
};
use serde_json::Value;

use super::fusion::{fusion_tool, nonempty, optional_text};
use crate::base64_json::from_base64;
use crate::json::stringify;
use crate::models::glb::validate_glb;
use crate::platform::files::FILE_KINDS;

pub struct ToolImportResult {
    pub tools: Vec<Tool>,
    /// Incoming tools already in the library, which the import did not add again.
    pub skipped: usize,
    pub warnings: Vec<String>,
}

/// The native library format's tag.
const NATIVE_FORMAT: &str = "openspindle-tool-library";

const MIB: usize = 1024 * 1024;

/// What a library may hold.
pub struct ToolLibraryLimits {
    pub tools: usize,
    /// A library's JSON: about 16 KB for each of 10,000 tools, above Fusion's records with their
    /// provenance (13 KB).
    pub json_bytes: usize,
}

pub const TOOL_LIBRARY_LIMITS: ToolLibraryLimits =
    ToolLibraryLimits { tools: TOOL_COUNT_LIMIT, json_bytes: 160 * MIB };

fn normalized_fusion_guid(value: Option<&str>) -> Option<String> {
    let guid: String = value?.trim().chars().filter(|character| !matches!(character, '{' | '}')).collect();
    let guid = guid.to_lowercase();
    (!guid.is_empty()).then_some(guid)
}

/// A limit in messages: "256 MB", "293 KB".
fn limit_text(bytes: usize) -> String {
    if bytes.is_multiple_of(MIB) {
        format!("{} MB", bytes / MIB)
    } else {
        openspindle_domain::primitives::format_bytes(bytes as u64)
    }
}

fn parse_json(data: &[u8], name: &str) -> Result<Value, String> {
    let invalid = || format!("{name} is not valid UTF-8 JSON.");
    let text = std::str::from_utf8(data).map_err(|_| invalid())?;
    serde_json::from_str(text.strip_prefix('\u{feff}').unwrap_or(text)).map_err(|_| invalid())
}

/// A file's library: its JSON.
fn document(bytes: &[u8], file_name: &str) -> Result<Value, String> {
    let max_bytes = FILE_KINDS.tool_library.max_bytes;
    let json_bytes = TOOL_LIBRARY_LIMITS.json_bytes;
    if bytes.len() > max_bytes {
        return Err(format!("Tool libraries must be {} or smaller.", limit_text(max_bytes)));
    }
    if bytes.starts_with(b"PK") {
        return Err(format!("{file_name} is a tool library archive, which this version cannot read yet."));
    }
    if bytes.len() > json_bytes {
        return Err(format!("Tool libraries must have {} of JSON or less.", limit_text(json_bytes)));
    }
    parse_json(bytes, file_name)
}

/// Native tool records name files only inside an archive ("models/1.glb"); outside one, a record
/// that names one cannot be read.
fn without_archive_files(items: &[Value], file_name: &str) -> Result<(), String> {
    for (index, item) in items.iter().enumerate() {
        for field in ["image", "model"] {
            let Some(Value::String(path)) = item.get(field) else { continue };
            if is_archive_path(path) {
                let name = match item.get("name") {
                    Some(Value::String(name)) if nonempty(item.get("name")) => name.clone(),
                    _ => format!("Tool {}", index + 1),
                };
                return Err(format!("{name}: {path} is not in {file_name}."));
            }
        }
    }
    Ok(())
}

/// `images/<file>` or `models/<file>` of an archive's known types.
fn is_archive_path(path: &str) -> bool {
    let Some((folder, file)) = path.split_once('/') else { return false };
    let extensions: &[&str] = match folder {
        "images" => &["webp", "png", "jpg", "jpeg", "gif", "svg"],
        "models" => &["glb"],
        _ => return false,
    };
    !file.is_empty()
        && !file.contains('/')
        && file.rsplit_once('.').is_some_and(|(stem, extension)| {
            !stem.is_empty() && extensions.contains(&extension.to_ascii_lowercase().as_str())
        })
}

/// Refuses a tool whose own 3D model is not one self-contained GLB, as a chosen one must be.
fn check_model(tool: &Tool) -> Result<(), String> {
    let Some(model) = tool.model.as_deref().filter(|model| model.starts_with("data:")) else { return Ok(()) };
    let base64 = model.split_once(',').map_or("", |(_, data)| data);
    from_base64(base64)
        .and_then(|bytes| validate_glb(&bytes, TOOL_MODEL_BYTES))
        .map_err(|error| format!("{}: {error}", tool.name))
}

/// JSON with object keys sorted, so equal content always serializes identically.
fn canonical(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut entries: Vec<(&String, &Value)> = map.iter().collect();
            entries.sort_by(|(a, _), (b, _)| a.encode_utf16().cmp(b.encode_utf16()));
            Value::Object(entries.into_iter().map(|(key, value)| (key.clone(), canonical(value))).collect())
        }
        Value::Array(items) => Value::Array(items.iter().map(canonical).collect()),
        other => other.clone(),
    }
}

/// Normalized tool content without its id: equal keys are exact duplicates.
fn tool_content_key(tool: &Tool) -> String {
    let mut value = serde_json::to_value(tool).unwrap_or(Value::Null);
    if let Value::Object(map) = &mut value {
        map.insert("id".into(), Value::String(String::new()));
    }
    stringify(&canonical(&value))
}

/// Import is atomic and never changes existing tools. The result holds additions only: Fusion
/// records whose GUID is already in the library and native tools whose content exactly matches
/// an existing tool are skipped, so re-importing a library adds only new or changed tools. It
/// refuses what would take the library past 10,000 tools.
pub fn import_tool_library(
    input: &[u8],
    file_name: &str,
    existing: &[Tool],
) -> Result<ToolImportResult, String> {
    let mut incoming: Vec<(Tool, Option<String>)> = vec![];
    let mut existing_content: Option<HashSet<String>> = None;
    let mut unchanged = 0;
    let data = document(input, file_name)?;
    let Value::Object(data) = data else { return Err(format!("{file_name} is not a tool library object.")) };
    let native = data.get("format").and_then(Value::as_str) == Some(NATIVE_FORMAT);
    if native {
        let tools = data.get("tools").and_then(Value::as_array);
        let supported = data.get("version").and_then(Value::as_f64) == Some(2.0)
            && data.get("units").and_then(Value::as_str) == Some("mm");
        let Some(tools) = tools.filter(|_| supported) else {
            return Err("Unsupported native tool library version or units.".into());
        };
        if tools.len() > TOOL_LIBRARY_LIMITS.tools {
            return Err("Tool library exceeds 10,000 tools.".into());
        }
        without_archive_files(tools, file_name)?;
        for stored in tools {
            let tool = read_tool(stored).map_err(|error| format!("Invalid native tool: {error}"))?;
            check_model(&tool)?;
            let content =
                existing_content.get_or_insert_with(|| existing.iter().map(tool_content_key).collect());
            if content.contains(&tool_content_key(&tool)) {
                unchanged += 1;
            } else {
                incoming.push((tool, None));
            }
        }
    } else if let Some(records) = data.get("data").and_then(Value::as_array) {
        if records.len() > TOOL_LIBRARY_LIMITS.tools {
            return Err("Tool library exceeds 10,000 tools.".into());
        }
        for (index, value) in records.iter().enumerate() {
            let Value::Object(record) = value else {
                return Err(format!("Tool {} is not an object.", index + 1));
            };
            let tool = fusion_tool(record, file_name, index)?;
            let guid = optional_text(record.get("guid"), "guid")?;
            incoming.push((tool, guid));
        }
    } else {
        return Err(format!("{file_name} does not contain a recognized tool library."));
    }
    let mut deduped: Vec<Tool> = vec![];
    let mut positions: HashMap<String, usize> = HashMap::new();
    let existing_guids: HashSet<String> = existing
        .iter()
        .filter(|tool| tool.source.as_ref().is_some_and(|source| source.format == ToolSourceFormat::Fusion))
        .filter_map(|tool| normalized_fusion_guid(fusion_guid(tool)))
        .collect();
    let mut skipped_guids: HashSet<String> = HashSet::new();
    let mut duplicates = 0;
    for (tool, guid) in incoming {
        let key = normalized_fusion_guid(guid.as_deref());
        if let Some(key) = key.as_ref().filter(|key| existing_guids.contains(*key)) {
            skipped_guids.insert(key.clone());
            continue;
        }
        match key.as_ref().and_then(|key| positions.get(key).copied()) {
            Some(position) => {
                duplicates += 1;
                let millimetres = |tool: &Tool| {
                    tool.source.as_ref().and_then(|source| source.unit) == Some(ToolSourceUnit::Millimeters)
                };
                if millimetres(&tool) && deduped.get(position).is_some_and(|kept| !millimetres(kept)) {
                    deduped[position] = tool;
                }
            }
            None => {
                if let Some(key) = key {
                    positions.insert(key, deduped.len());
                }
                deduped.push(tool);
            }
        }
    }
    let room = TOOL_LIBRARY_LIMITS.tools.saturating_sub(existing.len());
    if deduped.len() > room {
        return Err(format!(
            "The library has room for {} (it holds at most 10,000), and {file_name} adds {}.",
            plural(room, "more tool"),
            deduped.len()
        ));
    }
    let mut warnings: Vec<String> = vec![];
    let tools_word = |count: usize| if count == 1 { "tool" } else { "tools" };
    if !skipped_guids.is_empty() {
        warnings.push(format!(
            "Skipped {} Fusion {} already in the library.",
            skipped_guids.len(),
            tools_word(skipped_guids.len())
        ));
    }
    if unchanged > 0 {
        warnings
            .push(format!("Skipped {unchanged} unchanged {} already in the library.", tools_word(unchanged)));
    }
    if duplicates > 0 {
        warnings.push(format!(
            "Merged {duplicates} duplicate Fusion GUID record(s), preferring millimeter definitions."
        ));
    }
    let mut ids: HashSet<String> = existing.iter().map(|tool| tool.id.clone()).collect();
    let mut omitted = 0;
    for tool in &mut deduped {
        tool.id = unique_id(&tool.id, &mut ids);
        for warning in issue_messages(&tool.issues()) {
            if warnings.len() < 100 {
                warnings.push(format!("{}: {warning}", tool.name));
            } else {
                omitted += 1;
            }
        }
    }
    if omitted > 0 {
        warnings.push(format!("{omitted} additional geometry warnings."));
    }
    Ok(ToolImportResult { tools: deduped, skipped: skipped_guids.len() + unchanged, warnings })
}

/// The Fusion GUID a tool imported from Fusion keeps in its source record.
fn fusion_guid(tool: &Tool) -> Option<&str> {
    let raw: &JsonObject = tool.source.as_ref()?.raw.as_ref()?;
    raw.get("guid").and_then(Value::as_str)
}
