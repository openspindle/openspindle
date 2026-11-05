//! Autodesk Fusion's tool library JSON as a Tool: the geometry, holder, shaft and
//! cutting presets Fusion exports, converted to millimetres and degrees.
//!
//! The tool is built as JSON, then read as a stored tool is (`read_tool`), so a value a tool
//! cannot take (a fractional flute count, say) is refused with the reason it cannot.

use std::collections::HashSet;

use openspindle_domain::tools::tool::{
    Tool, ToolKind, create_preset, create_tool, default_probe_profile, is_json, read_tool, unique_id,
};
use openspindle_machine_contract::primitives::utf16_length;
use openspindle_nc::numbers::{round_half_up, trim_space};
use serde_json::{Value, json};

use crate::json::{JsonObject, number};

/// Whether a value is text with something printable, of at most 4096 characters.
pub fn nonempty(value: Option<&Value>) -> bool {
    matches!(value, Some(Value::String(text)) if !trim_space(text).is_empty() && utf16_length(text) <= 4096)
}

/// Optional text: none for nothing or "", else trimmed (none when blank); fails for anything
/// but text.
pub fn optional_text(value: Option<&Value>, field: &str) -> Result<Option<String>, String> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) if text.is_empty() => Ok(None),
        Some(Value::String(text)) => {
            let trimmed = trim_space(text);
            Ok((!trimmed.is_empty()).then(|| trimmed.to_owned()))
        }
        Some(_) => Err(format!("{field} must be text.")),
    }
}

/// The text as JSON, null for none.
fn text_value(text: Option<String>) -> Value {
    text.map_or(Value::Null, Value::String)
}

/// An optional finite number, scaled; null for none.
fn optional_number(value: Option<&Value>, field: &str, scale: f64) -> Result<Value, String> {
    match value {
        None | Some(Value::Null) => Ok(Value::Null),
        Some(Value::Number(found)) => {
            // Converting inches leaves float noise (3/8″ is 9.524999999999999 mm); a nanometre is
            // plenty.
            if scale == 1.0 {
                return Ok(Value::Number(found.clone()));
            }
            let value = found.as_f64().unwrap_or(f64::NAN);
            Ok(number(round_half_up(value * scale * 1e6) / 1e6))
        }
        Some(_) => Err(format!("{field} must be a finite number.")),
    }
}

/// An optional boolean; null for none.
fn optional_boolean(value: Option<&Value>, field: &str) -> Result<Value, String> {
    match value {
        None | Some(Value::Null) => Ok(Value::Null),
        Some(Value::Bool(flag)) => Ok(Value::Bool(*flag)),
        Some(_) => Err(format!("{field} must be true or false.")),
    }
}

/// Millimetres per unit of a Fusion record.
fn unit_scale(unit: Option<&Value>) -> Result<f64, String> {
    match unit.and_then(Value::as_str) {
        Some("millimeters") => Ok(1.0),
        Some("inches") => Ok(25.4),
        _ => Err("Fusion tool unit must be millimeters or inches.".to_owned()),
    }
}

/// An object, or an empty one for nothing.
fn object_or_empty(value: Option<&Value>, field: &str) -> Result<JsonObject, String> {
    match value {
        None | Some(Value::Null) => Ok(JsonObject::new()),
        Some(Value::Object(map)) => Ok(map.clone()),
        Some(_) => Err(format!("{field} must be an object.")),
    }
}

/// A Fusion holder's or shaft's `segments` ("holder" or "shaft" names it in messages).
fn import_segments(value: &JsonObject, part: &str, scale: f64) -> Result<Value, String> {
    let segments = match value.get("segments") {
        None => &[][..],
        Some(Value::Array(segments)) => segments.as_slice(),
        Some(_) => return Err(format!("{part}.segments must be an array.")),
    };
    let mut imported = Vec::with_capacity(segments.len());
    for segment in segments {
        let Some(segment) = segment.as_object() else {
            return Err(format!("{part} segment must be an object."));
        };
        let height = optional_number(segment.get("height"), "segment.height", scale)?;
        let upper = optional_number(segment.get("upper-diameter"), "segment.upper-diameter", scale)?;
        let lower = optional_number(segment.get("lower-diameter"), "segment.lower-diameter", scale)?;
        imported.push(json!({ "height": height, "upperDiameter": upper, "lowerDiameter": lower }));
    }
    Ok(Value::Array(imported))
}

/// The scale of a holder's or shaft's own unit, or the tool's.
fn part_scale(value: &JsonObject, tool_scale: f64) -> Result<f64, String> {
    match value.get("unit") {
        None => Ok(tool_scale),
        unit => unit_scale(unit),
    }
}

fn import_holder(value: Option<&Value>, tool_scale: f64) -> Result<Value, String> {
    let value = match value {
        None | Some(Value::Null) => return Ok(Value::Null),
        Some(Value::Object(value)) => value,
        Some(_) => return Err("holder must be an object.".to_owned()),
    };
    let scale = part_scale(value, tool_scale)?;
    let name = text_value(optional_text(value.get("description"), "holder.description")?);
    let vendor = text_value(optional_text(value.get("vendor"), "holder.vendor")?);
    let product_id = text_value(optional_text(value.get("product-id"), "holder.product-id")?);
    let product_link = text_value(optional_text(value.get("product-link"), "holder.product-link")?);
    let gauge_length = optional_number(value.get("gaugeLength"), "holder.gaugeLength", scale)?;
    let segments = import_segments(value, "holder", scale)?;
    Ok(json!({
        "name": name,
        "vendor": vendor,
        "productId": product_id,
        "productLink": product_link,
        "gaugeLength": gauge_length,
        "segments": segments,
    }))
}

fn import_shaft(value: Option<&Value>, tool_scale: f64) -> Result<Value, String> {
    let value = match value {
        None | Some(Value::Null) => return Ok(json!({ "segments": [] })),
        Some(Value::Object(value)) => value,
        Some(_) => return Err("shaft must be an object.".to_owned()),
    };
    let scale = part_scale(value, tool_scale)?;
    Ok(json!({ "segments": import_segments(value, "shaft", scale)? }))
}

/// Fusion's tapered type ("tapered_bull_nose") as the tip it gives ("bull nose").
fn tapered_tip(value: Option<&Value>) -> Result<Option<String>, String> {
    let Some(kind) = optional_text(value, "tapered-type")? else { return Ok(None) };
    let rest = match kind.get(..7) {
        Some(prefix) if prefix.eq_ignore_ascii_case("tapered") => {
            kind[7..].trim_start_matches(|c: char| c == '_' || c == '-' || openspindle_nc::block::is_space(c))
        }
        _ => kind.as_str(),
    };
    let mut spaced = String::with_capacity(rest.len());
    let mut gap = false;
    for character in rest.chars() {
        if character == '_' || character == '-' {
            if !gap {
                spaced.push(' ');
            }
            gap = true;
        } else {
            spaced.push(character);
            gap = false;
        }
    }
    let tip = trim_space(&spaced);
    Ok((!tip.is_empty()).then(|| tip.to_owned()))
}

/// A preset's stock material: its text, or a Fusion material's query or category, where the
/// category "all" names none.
fn preset_material(value: Option<&Value>) -> Option<String> {
    match value {
        Some(Value::String(text)) => Some(text.clone()),
        Some(Value::Object(material)) => {
            let query = material.get("query").and_then(Value::as_str).map(trim_space).unwrap_or("");
            if !query.is_empty() {
                return Some(query.to_owned());
            }
            let category = material.get("category").and_then(Value::as_str).map(trim_space).unwrap_or("");
            (!category.is_empty() && category.to_lowercase() != "all").then(|| category.to_owned())
        }
        _ => None,
    }
}

const FEET: f64 = 0.3048;

/// The geometry lengths, by their field and Fusion's key.
const GEOMETRY_LENGTHS: [(&str, &str); 14] = [
    ("shankDiameter", "SFDM"),
    ("fluteLength", "LCF"),
    ("overallLength", "OAL"),
    ("bodyLength", "LB"),
    ("shoulderLength", "shoulder-length"),
    ("shoulderDiameter", "shoulder-diameter"),
    ("tipDiameter", "tip-diameter"),
    ("tipLength", "tip-length"),
    ("cornerRadius", "RE"),
    ("assemblyGaugeLength", "assemblyGaugeLength"),
    ("threadPitchMin", "TPN"),
    ("threadPitchMax", "TPX"),
    ("maxDiameter", "DCX"),
    ("upperRadius", "upper-radius"),
];

/// A preset's feeds and steps, by their field and Fusion's key.
const PRESET_FIELDS: [(&str, &str); 11] = [
    ("feedRate", "v_f"),
    ("plungeFeed", "v_f_plunge"),
    ("rampFeed", "v_f_ramp"),
    ("leadInFeed", "v_f_leadIn"),
    ("leadOutFeed", "v_f_leadOut"),
    ("transitionFeed", "v_f_transition"),
    ("retractFeed", "v_f_retract"),
    ("feedPerTooth", "f_z"),
    ("feedPerRevolution", "f_n"),
    ("stepover", "stepover"),
    ("stepdown", "stepdown"),
];

/// A JSON object of a serializable value, empty if it is none.
fn object_of<T: serde::Serialize>(value: &T) -> JsonObject {
    match serde_json::to_value(value) {
        Ok(Value::Object(map)) => map,
        _ => JsonObject::new(),
    }
}

/// Sets a field of an object held at `key` of `tool`.
fn set_in(tool: &mut JsonObject, key: &str, field: &str, value: Value) {
    if let Some(Value::Object(part)) = tool.get_mut(key) {
        part.insert(field.to_owned(), value);
    }
}

/// What a tool's Fusion record imports as today. Fails with the first problem it has.
pub fn fusion_tool(raw: &JsonObject, file_name: &str, index: usize) -> Result<Tool, String> {
    let ordinal = index + 1;
    let kind = match raw.get("type") {
        kind @ Some(Value::String(text)) if nonempty(kind) => text.clone(),
        _ => return Err(format!("Tool {ordinal} has no Fusion type.")),
    };
    let raw_value = Value::Object(raw.clone());
    if !is_json(&raw_value) {
        return Err(format!("Tool {ordinal} contains invalid JSON values."));
    }
    let scale = unit_scale(raw.get("unit"))?;
    let mut tool = object_of(&create_tool(&[]));
    let id = optional_text(raw.get("guid"), "guid")?.unwrap_or_else(|| format!("imported-tool-{ordinal}"));
    tool.insert("id".into(), Value::String(id));
    tool.insert("kind".into(), Value::String(kind.clone()));
    // Fusion does not say what a probe senses: it gets the profile any probe starts with.
    let probe = default_probe_profile(&ToolKind::of(&kind))
        .map_or(Value::Null, |profile| Value::Object(object_of(&profile)));
    tool.insert("probe".into(), probe);
    let name = match optional_text(raw.get("description"), "description")? {
        Some(name) => name,
        None => {
            optional_text(raw.get("product-id"), "product-id")?.unwrap_or_else(|| format!("{kind} {ordinal}"))
        }
    };
    tool.insert("name".into(), Value::String(name.clone()));
    for (field, key) in [
        ("vendor", "vendor"),
        ("productId", "product-id"),
        ("productLink", "product-link"),
        ("vendorDescription", "vendor-description"),
        ("material", "BMC"),
        ("grade", "GRADE"),
        ("coating", "coating"),
        ("notes", "notes"),
    ] {
        tool.insert(field.into(), text_value(optional_text(raw.get(key), key)?));
    }
    let geometry = object_or_empty(raw.get("geometry"), "geometry")?;
    tool.insert("diameter".into(), optional_number(geometry.get("DC"), "geometry.DC", scale)?);
    tool.insert("flutes".into(), optional_number(geometry.get("NOF"), "geometry.NOF", 1.0)?);
    for (field, key) in GEOMETRY_LENGTHS {
        let value = optional_number(geometry.get(key), &format!("geometry.{key}"), scale)?;
        set_in(&mut tool, "geometry", field, value);
    }
    for (field, key) in [
        ("pointAngle", "SIG"),
        ("taperAngle", "TA"),
        ("threadProfileAngle", "thread-profile-angle"),
        ("numberOfTeeth", "NT"),
    ] {
        let value = optional_number(geometry.get(key), &format!("geometry.{key}"), 1.0)?;
        set_in(&mut tool, "geometry", field, value);
    }
    let handedness = match optional_boolean(geometry.get("HAND"), "geometry.HAND")? {
        Value::Bool(true) => json!("right"),
        Value::Bool(false) => json!("left"),
        _ => Value::Null,
    };
    set_in(&mut tool, "geometry", "handedness", handedness);
    let tip = text_value(tapered_tip(raw.get("tapered-type"))?);
    set_in(&mut tool, "geometry", "taperedTip", tip);
    let thread_tip = text_value(optional_text(geometry.get("thread-tip-type"), "geometry.thread-tip-type")?);
    set_in(&mut tool, "geometry", "threadTip", thread_tip);
    let coolant = optional_boolean(geometry.get("CSP"), "geometry.CSP")?;
    set_in(&mut tool, "geometry", "coolantThrough", coolant);
    let holder = if kind == "holder" { Some(&raw_value) } else { raw.get("holder") };
    tool.insert("holder".into(), import_holder(holder, scale)?);
    tool.insert("shaft".into(), import_shaft(raw.get("shaft"), scale)?);
    let post = object_or_empty(raw.get("post-process"), "post-process")?;
    let mut post_process = JsonObject::new();
    for (field, key) in [
        ("number", "number"),
        ("diameterOffset", "diameter-offset"),
        ("lengthOffset", "length-offset"),
        ("turret", "turret"),
    ] {
        post_process
            .insert(field.into(), optional_number(post.get(key), &format!("post-process.{key}"), 1.0)?);
    }
    for (field, key) in
        [("manualToolChange", "manual-tool-change"), ("breakControl", "break-control"), ("liveTool", "live")]
    {
        post_process.insert(field.into(), optional_boolean(post.get(key), &format!("post-process.{key}"))?);
    }
    post_process
        .insert("comment".into(), text_value(optional_text(post.get("comment"), "post-process.comment")?));
    tool.insert("postProcess".into(), Value::Object(post_process));
    let start = object_or_empty(raw.get("start-values"), "start-values")?;
    let presets = match start.get("presets") {
        None => &[][..],
        Some(Value::Array(presets)) => presets.as_slice(),
        Some(_) => return Err("start-values.presets must be an array.".to_owned()),
    };
    let speed_scale = if raw.get("unit").and_then(Value::as_str) == Some("inches") { FEET } else { 1.0 };
    let mut preset_ids = HashSet::new();
    let mut imported = Vec::with_capacity(presets.len());
    for (preset_index, value) in presets.iter().enumerate() {
        let Some(value) = value.as_object() else {
            return Err("A Fusion preset must be an object.".to_owned());
        };
        let mut preset = object_of(&create_preset(&[]));
        let preferred = optional_text(value.get("guid"), "preset.guid")?
            .unwrap_or_else(|| format!("preset-{}", preset_index + 1));
        preset.insert("id".into(), Value::String(unique_id(&preferred, &mut preset_ids)));
        let name = optional_text(value.get("name"), "preset.name")?
            .unwrap_or_else(|| format!("Preset {}", preset_index + 1));
        preset.insert("name".into(), Value::String(name));
        preset.insert("material".into(), text_value(preset_material(value.get("material"))));
        preset.insert(
            "description".into(),
            text_value(optional_text(value.get("description"), "preset.description")?),
        );
        preset.insert("rpm".into(), optional_number(value.get("n"), "preset.n", 1.0)?);
        preset.insert("rampRpm".into(), optional_number(value.get("n_ramp"), "preset.n_ramp", 1.0)?);
        // Fusion gives surface speed in metres per minute, or feet per minute for inch tools.
        preset.insert("cuttingSpeed".into(), optional_number(value.get("v_c"), "preset.v_c", speed_scale)?);
        preset
            .insert("rampAngle".into(), optional_number(value.get("ramp-angle"), "preset.ramp-angle", 1.0)?);
        for (field, key) in PRESET_FIELDS {
            preset.insert(field.into(), optional_number(value.get(key), &format!("preset.{key}"), scale)?);
        }
        preset.insert(
            "useStepover".into(),
            optional_boolean(value.get("use-stepover"), "preset.use-stepover")?,
        );
        preset.insert(
            "useStepdown".into(),
            optional_boolean(value.get("use-stepdown"), "preset.use-stepdown")?,
        );
        preset.insert(
            "coolant".into(),
            text_value(optional_text(value.get("tool-coolant"), "preset.tool-coolant")?),
        );
        preset.insert(
            "useFeedPerRevolution".into(),
            optional_boolean(value.get("use-feed-per-revolution"), "preset.use-feed-per-revolution")?,
        );
        imported.push(Value::Object(preset));
    }
    tool.insert("presets".into(), Value::Array(imported));
    tool.insert(
        "source".into(),
        json!({
            "format": "fusion",
            "fileName": file_name,
            "unit": raw.get("unit").cloned().unwrap_or(Value::Null),
            "raw": raw_value,
        }),
    );
    read_tool(&Value::Object(tool)).map_err(|error| format!("{name}: {error}"))
}
