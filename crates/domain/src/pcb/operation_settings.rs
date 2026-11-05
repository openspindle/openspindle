//! What a PCB operation is and the cutting values its tool supplies.

use openspindle_nc::block::is_space;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::excellon::hole_size_count;
use super::inputs::role_label;
use super::manifest::{DrillMethod, PARAMETERS, ParameterKind, is_drill_file};
use super::operation_data::{PCBOperationData, PcbFile, Values};
use crate::tools::tool::{CuttingPreset, Tool};
use openspindle_nc::numbers::round_half_up;
use openspindle_nc::numbers::{fixed, number_text, parse_number};

/// The group of operations a file's role makes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OperationGroup {
    Isolation,
    Mask,
    Drilling,
    Outline,
}

/// How an operation cuts: its group, with holes milled by an end mill apart from drilled ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Machining {
    Isolation,
    Mask,
    Drilling,
    Outline,
    MillDrilling,
}

/// Lower case, `-` and `_` as spaces, runs of whitespace as one space, trimmed.
fn normalized(value: &str) -> String {
    let lower = value.to_lowercase().replace(['-', '_'], " ");
    lower.split(is_space).filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" ")
}

fn tapered(tool: &Tool) -> bool {
    let kind = normalized(tool.kind.name());
    kind.contains("chamfer") || kind.contains("engraving")
}

pub fn operation_group(role: Option<&str>) -> Option<OperationGroup> {
    match role? {
        "front" | "back" => Some(OperationGroup::Isolation),
        "front-mask" | "back-mask" => Some(OperationGroup::Mask),
        "drill" => Some(OperationGroup::Drilling),
        "outline" => Some(OperationGroup::Outline),
        _ => None,
    }
}

/// How a drill file's operation makes its holes: as chosen in its Operation field (Drill, or
/// Mill drill), else milled for a file of several hole sizes, which one drill cannot make.
pub fn drill_method(data: &PCBOperationData) -> DrillMethod {
    match data.values.get("drillMethod").and_then(Value::as_str) {
        Some("drill") => DrillMethod::Drill,
        Some("mill") => DrillMethod::Mill,
        _ if data.file.role == "drill" && hole_size_count(&data.file.content) > 1 => DrillMethod::Mill,
        _ => DrillMethod::Drill,
    }
}

/// A drill file's holes made with one end mill: an operation kind of its own.
pub const MILL_DRILL: &str = "mill-drill";

/// What a file's operation can be, as its Operation field offers it.
pub fn operation_kinds(file: &PcbFile) -> &'static [&'static str] {
    if is_drill_file(&file.name, &file.content) {
        &["drill", MILL_DRILL]
    } else {
        &["front", "back", "front-mask", "back-mask", "outline"]
    }
}

/// The file's role, or none ("") when the file cannot make it (a Gerber set to Drill, which
/// pcb2gcode crashes on): the operation then waits for its Operation to be chosen again.
pub fn operation_role(file: &PcbFile) -> &str {
    let role = file.role.as_str();
    if role.is_empty() || is_drill_file(&file.name, &file.content) == (role == "drill") { role } else { "" }
}

/// What an operation is: its file's role, with a drill file whose holes an end mill makes
/// being Mill drill. The data keeps the role and the drill method.
pub fn operation_kind(data: &PCBOperationData) -> String {
    let role = operation_role(&data.file);
    if role == "drill" && drill_method(data) == DrillMethod::Mill {
        MILL_DRILL.to_owned()
    } else {
        role.to_owned()
    }
}

pub fn operation_kind_label(kind: &str) -> &'static str {
    if kind == MILL_DRILL { "Mill Drill" } else { role_label(kind) }
}

fn machining(role: Option<&str>, method: DrillMethod) -> Option<Machining> {
    Some(match operation_group(role)? {
        OperationGroup::Drilling if method == DrillMethod::Mill => Machining::MillDrilling,
        OperationGroup::Drilling => Machining::Drilling,
        OperationGroup::Isolation => Machining::Isolation,
        OperationGroup::Mask => Machining::Mask,
        OperationGroup::Outline => Machining::Outline,
    })
}

/// Tool types the app's chooser opens on; any tool in the library can still be chosen.
fn recommended(kind: Machining) -> &'static [&'static str] {
    match kind {
        Machining::Isolation => {
            &["flat end mill", "bull nose end mill", "bull end mill", "chamfer mill", "engraving"]
        }
        Machining::Mask => &["flat end mill", "chamfer mill", "engraving"],
        Machining::Outline => &["flat end mill"],
        Machining::Drilling => &["drill"],
        Machining::MillDrilling => &["flat end mill"],
    }
}

pub fn recommended_kinds(role: Option<&str>, method: DrillMethod) -> Vec<String> {
    machining(role, method)
        .map_or_else(Vec::new, |kind| recommended(kind).iter().map(|kind| kind.to_string()).collect())
}

/// `\bpcb\b`, case-insensitive: "pcb" between characters that are not ASCII word characters.
fn names_pcb(name: &str) -> bool {
    let bytes = name.as_bytes();
    let word = |byte: Option<&u8>| byte.is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'_');
    (0..bytes.len().saturating_sub(2)).any(|at| {
        bytes[at..at + 3].eq_ignore_ascii_case(b"pcb")
            && !word(at.checked_sub(1).and_then(|before| bytes.get(before)))
            && !word(bytes.get(at + 3))
    })
}

/// A preset named PCB, else one for the stock material; never an arbitrary first preset.
pub fn preferred_preset<'a>(
    tool: Option<&'a Tool>,
    stock_material: Option<&str>,
) -> Option<&'a CuttingPreset> {
    let tool = tool?;
    if let Some(pcb) = tool.presets.iter().find(|preset| names_pcb(&preset.name)) {
        return Some(pcb);
    }
    let material = normalized(stock_material.unwrap_or(""));
    if material.is_empty() {
        return None;
    }
    tool.presets.iter().find(|preset| {
        normalized(&preset.name) == material
            || normalized(preset.material.as_deref().unwrap_or("")) == material
    })
}

const DEGREES: f64 = std::f64::consts::PI / 180.0;

/// Half a tapered tip's included angle: half its point angle, else its taper angle.
fn taper_half_angle(tool: &Tool) -> Option<f64> {
    let geometry = &tool.geometry;
    if let Some(point) = geometry.point_angle.filter(|angle| *angle > 0.0 && *angle < 180.0) {
        return Some(point / 2.0);
    }
    geometry.taper_angle.filter(|angle| *angle > 0.0 && *angle < 90.0)
}

/// The width a tool cuts at the given depth (negative, in mm). A tapered tip widens with depth,
/// tip + 2 × depth × tan(half angle), to the micrometre; without a depth or an angle it is the
/// tip itself.
fn cutting_diameter(tool: &Tool, cut_depth: Option<&Value>) -> Option<f64> {
    if !tapered(tool) {
        return tool.diameter;
    }
    let tip = tool.geometry.tip_diameter;
    let half = taper_half_angle(tool);
    let depth = match cut_depth {
        Some(Value::String(depth)) => -parse_number(depth),
        _ => f64::NAN,
    };
    let (Some(tip), Some(half)) = (tip, half) else { return tip };
    if depth.is_nan() || depth <= 0.0 {
        return Some(tip);
    }
    Some(parse_number(&fixed(tip + 2.0 * depth * (half * DEGREES).tan(), 3)))
}

fn inherited_fields(kind: Machining) -> &'static [&'static str] {
    match kind {
        Machining::Isolation => &["zwork", "millDiameter", "millFeed", "millVertfeed", "millSpeed"],
        Machining::Mask => &["maskDepth", "maskDiameter", "maskFeed", "maskVertfeed", "maskSpeed"],
        Machining::Drilling => &["drillFeed", "drillSpeed"],
        Machining::MillDrilling => {
            &["milldrillDiameter", "milldrillInfeed", "milldrillFeed", "drillFeed", "drillSpeed"]
        }
        Machining::Outline => &["cutterDiameter", "cutFeed", "cutVertfeed", "cutSpeed", "cutInfeed"],
    }
}

/// The cutting values a tool's geometry supplies: they follow the tool, never a preset.
pub const GEOMETRY_FIELDS: [&str; 4] =
    ["millDiameter", "maskDiameter", "cutterDiameter", "milldrillDiameter"];

/// Required cutting values, supplied by the tool and preset or entered explicitly.
pub fn tool_fields(role: Option<&str>, method: DrillMethod) -> Vec<String> {
    machining(role, method)
        .map_or_else(Vec::new, |kind| inherited_fields(kind).iter().map(|field| field.to_string()).collect())
}

/// How many decimals a number is written with.
fn precision(value: f64) -> f64 {
    let text = number_text(value).to_lowercase();
    let (mantissa, exponent) = text.split_once('e').unwrap_or((&text, "0"));
    let decimals = mantissa.split_once('.').map_or(0, |(_, fraction)| fraction.len());
    (decimals as f64 - parse_number(exponent)).max(0.0)
}

/// Sets a number parameter's value as a tool or preset reads, snapped to its step within its
/// range; a reading that is not a finite number sets nothing.
fn put(values: &mut Values, id: &str, reading: Option<f64>) {
    let Some(mut value) = reading.filter(|reading| reading.is_finite()) else { return };
    let Some(field) = PARAMETERS.iter().find(|parameter| parameter.id == id) else { return };
    let ParameterKind::Number { min, max, step, .. } = field.kind else { return };
    if value >= min && value <= max && step > 0.0 {
        let places = precision(step).max(precision(min)).min(12.0) as u32;
        value = parse_number(&fixed(min + round_half_up((value - min) / step) * step, places));
    }
    values.insert(id.to_owned(), Value::String(number_text(value)));
}

/// The values a tool and preset supply; `edits` are the operation's own values, whose depth
/// the effective cutting diameter follows. Values outside a parameter's range stay visible for
/// validation; never clamp them.
pub fn tool_values(
    role: Option<&str>,
    method: DrillMethod,
    tool: Option<&Tool>,
    preset: Option<&CuttingPreset>,
    edits: &Values,
) -> Values {
    let mut values = Values::new();
    let Some(tool) = tool else { return values };
    let feed_rate = preset.and_then(|preset| preset.feed_rate);
    let plunge_feed = preset.and_then(|preset| preset.plunge_feed);
    let rpm = preset.and_then(|preset| preset.rpm);
    let stepdown =
        preset.filter(|preset| preset.use_stepdown == Some(true)).and_then(|preset| preset.stepdown);
    match machining(role, method) {
        Some(Machining::Isolation) => {
            put(&mut values, "millFeed", feed_rate);
            put(&mut values, "millVertfeed", plunge_feed);
            put(&mut values, "millSpeed", rpm);
            // Copper isolation uses one depth; the preset's enabled stepdown supplies it.
            if let Some(stepdown) = stepdown {
                put(&mut values, "zwork", Some(-stepdown));
            }
            // A tapered tip cuts wider the deeper it goes; an entered width still wins.
            let depth = edits.get("zwork").or(values.get("zwork")).cloned();
            put(&mut values, "millDiameter", cutting_diameter(tool, depth.as_ref()));
        }
        Some(Machining::Mask) => {
            put(&mut values, "maskFeed", feed_rate);
            put(&mut values, "maskVertfeed", plunge_feed);
            put(&mut values, "maskSpeed", rpm);
            // Mask depth is entered independently; a copper preset's stepdown never supplies it.
            put(&mut values, "maskDiameter", cutting_diameter(tool, edits.get("maskDepth")));
        }
        Some(Machining::Outline) => {
            put(&mut values, "cutterDiameter", tool.diameter);
            put(&mut values, "cutFeed", feed_rate);
            put(&mut values, "cutVertfeed", plunge_feed);
            put(&mut values, "cutSpeed", rpm);
            put(&mut values, "cutInfeed", stepdown);
        }
        Some(Machining::Drilling) => {
            // Diameter belongs to the Excellon table, never to a substitute selected tool.
            put(&mut values, "drillFeed", plunge_feed);
            put(&mut values, "drillSpeed", rpm);
        }
        Some(Machining::MillDrilling) => {
            // One end mill makes every hole, circling those wider than itself.
            put(&mut values, "milldrillDiameter", tool.diameter);
            put(&mut values, "milldrillFeed", feed_rate);
            put(&mut values, "drillFeed", plunge_feed);
            put(&mut values, "drillSpeed", rpm);
            put(&mut values, "milldrillInfeed", stepdown);
        }
        None => {}
    }
    values
}
