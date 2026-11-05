//! The markers Makera CAM writes in its programs.

use std::collections::{BTreeMap, HashMap};

use openspindle_machine_contract::primitives::utf16_length;
use openspindle_nc::block::is_space;

use crate::nc::cam_markers::{CamMarkers, ProgramTool, ProgramToolpaths, ProgramTools, cam_label};
use crate::stock::stock::Stock;
use openspindle_nc::numbers::{parse_number, trim_space};

/// A key and value as `entry.slice(0, separator)` and `entry.slice(separator + 1)` take them:
/// without `=`, the key is the entry less its last character and the value the whole entry.
fn split_entry(entry: &str) -> (String, String) {
    match entry.find('=') {
        Some(separator) => (entry[..separator].to_owned(), entry[separator + 1..].to_owned()),
        None => {
            let key = entry.char_indices().last().map_or("", |(index, _)| &entry[..index]);
            (key.to_owned(), entry.to_owned())
        }
    }
}

fn metadata(lines: &[String], tag: &str) -> HashMap<String, String> {
    let prefix = format!(";@MKR|{tag}|");
    let Some(line) = lines.iter().find(|value| trim_space(value).starts_with(&prefix)) else {
        return HashMap::new();
    };
    trim_space(line).split('|').skip(2).map(split_entry).collect()
}

/// Stock described by Makera CAM markers (`;@MKR|STOCK|` cuboid size and `;@MKR|MATERIAL|`).
/// Without markers the result is None: a program that does not describe its stock never
/// inherits one. Neither does one whose markers, names included, do not make a valid stock.
fn stock_from_metadata(lines: &[String], file_name: &str) -> Option<Stock> {
    let source_stock = metadata(lines, "STOCK");
    if source_stock.get("id").map(String::as_str) != Some("cuboid") {
        return None;
    }
    let material = metadata(lines, "MATERIAL");
    let units = metadata(lines, "UNIT").get("value").cloned();
    let scale = if matches!(units.as_deref(), Some("in" | "inch")) { 25.4 } else { 1.0 };
    let filled = |key: &str| material.get(key).filter(|value| !value.is_empty()).cloned();
    // `Number(undefined)` is NaN, which no stock takes.
    let size = |key: &str| source_stock.get(key).map_or(f64::NAN, |value| parse_number(value)) * scale;
    // Its own id, not the fallback's, which would pass it off as that library stock. Every other
    // field of the fallback is replaced too.
    let unspecified =
        Stock::unspecified(&format!("source-{file_name}"), [size("length"), size("width"), size("height")]);
    let stock = Stock {
        name: filled("name2").or_else(|| filled("name1")).unwrap_or(unspecified.name.clone()),
        material: filled("name1").unwrap_or(unspecified.material.clone()),
        ..unspecified
    };
    stock.validate().is_ok().then_some(stock)
}

/// A Makera CAM marker (`;@MKR|TYPE|key=value|…`): its type, upper case, and its values.
struct Marker {
    r#type: String,
    values: HashMap<String, String>,
}

/// Whether a line starts, after whitespace, with `;@MKR|` of either case.
fn is_marker(line: &str) -> bool {
    let rest = line.trim_start_matches(is_space);
    rest.get(..6).is_some_and(|start| start.eq_ignore_ascii_case(";@MKR|"))
}

fn marker(line: &str) -> Option<Marker> {
    if !is_marker(line) || utf16_length(line) > 4096 {
        return None;
    }
    let trimmed = trim_space(line);
    let mut parts = trimmed.get(6..).unwrap_or("").split('|');
    let r#type = parts.next().unwrap_or("").to_uppercase();
    let mut values = HashMap::new();
    for part in parts {
        if let Some(equals) = part.find('=').filter(|equals| *equals > 0) {
            values.insert(part[..equals].to_owned(), part[equals + 1..].to_owned());
        }
    }
    Some(Marker { r#type, values })
}

/// Where Makera CAM's toolpaths start (`;@MKR|TOOLPATH_START|toolpath_number=…`), named as its
/// header defines them (`;@MKR|TOOLPATH|number=…|name=…`), else by their number. Duplicate names
/// are legitimate: the toolpath's number is its identity, and its first definition names it.
fn toolpaths(lines: &[String]) -> Option<ProgramToolpaths> {
    let mut definitions: HashMap<String, String> = HashMap::new();
    let mut starts: Vec<(usize, String)> = Vec::new();
    let mut marked = false;
    for (index, line) in lines.iter().enumerate() {
        let Some(entry) = marker(line) else { continue };
        if entry.r#type == "TOOLPATH_START" {
            marked = true;
            if let Some(number) = entry.values.get("toolpath_number").filter(|number| !number.is_empty()) {
                starts.push((index, number.clone()));
            }
        }
        let name = cam_label(entry.values.get("name").map(String::as_str));
        if entry.r#type == "TOOLPATH"
            && let Some(number) = entry.values.get("number").filter(|number| !number.is_empty())
            && let Some(name) = name
            && !definitions.contains_key(number)
        {
            definitions.insert(number.clone(), name);
        }
    }
    if !marked {
        return None;
    }
    Some(
        starts
            .into_iter()
            .map(|(index, number)| {
                let name = definitions.get(&number).cloned().unwrap_or_else(|| format!("Toolpath {number}"));
                (index, name)
            })
            .collect::<BTreeMap<_, _>>(),
    )
}

/// Makera CAM's tool types as tool libraries name them; others are left to the size and name.
fn tool_kind(kind: &str) -> Option<&'static str> {
    match kind {
        "flat end" => Some("flat end mill"),
        "ball end" | "ball nose" => Some("ball end mill"),
        "drill" => Some("drill"),
        _ => None,
    }
}

/// The tools Makera CAM's header describes (`;@MKR|TOOL|number=…|name=…|type=…|diameter=…|
/// flutelength=…`), in millimetres; None without them. Ordered by number.
fn tools(lines: &[String]) -> Option<ProgramTools> {
    let unit = metadata(lines, "UNIT").get("value").cloned();
    let scale = if matches!(unit.as_deref(), Some("in" | "inch")) { 25.4 } else { 1.0 };
    let mut described = ProgramTools::new();
    for line in lines {
        let Some(entry) = marker(line).filter(|entry| entry.r#type == "TOOL") else { continue };
        let number = entry.values.get("number").map_or(f64::NAN, |value| parse_number(value));
        if !number.is_finite() || number.fract() != 0.0 || number < 0.0 {
            continue;
        }
        let number = number as i64;
        if described.contains_key(&number) {
            continue;
        }
        let measure = |key: &str| {
            let value = entry.values.get(key).map_or(f64::NAN, |value| parse_number(value));
            (value.is_finite() && value > 0.0).then_some(value * scale)
        };
        // `String(undefined)` is "undefined", which names no kind.
        let kind = entry.values.get("type").and_then(|kind| tool_kind(&trim_space(kind).to_lowercase()));
        let tool = ProgramTool {
            number,
            name: cam_label(entry.values.get("name").map(String::as_str)),
            diameter: measure("diameter"),
            flute_length: measure("flutelength"),
            kind: kind.map(str::to_owned),
            product_id: None,
            vendor: None,
        };
        // A name alone would fit any tool: without a size or kind, the number picks it.
        if tool.diameter.is_some() || tool.kind.is_some() {
            described.insert(number, tool);
        }
    }
    (!described.is_empty()).then_some(described)
}

/// The markers Makera CAM writes in its programs.
pub const MAKERA_CAM: CamMarkers = CamMarkers { toolpaths, stock: stock_from_metadata, tools: Some(tools) };
