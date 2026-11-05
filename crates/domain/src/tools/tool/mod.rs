//! The tool model: a library tool's schema, its derived types, and the pure operations
//! on it (validation, factories, comparison keys). Reading and writing tools in a file format
//! lives in the formats crate (`tool_library`), which uses this model; this module
//! never reads a file format.
//!
//! A tool is read as its type says, refusing keys it does not name; `Tool::issues` checks the
//! rest: lengths and counts in range, text within its limit, a bundled or embedded picture and
//! model, unique preset ids, and the physical rules.

use openspindle_nc::block::is_space;
use serde::{Deserialize, Serialize};

mod check;
mod library;
pub use check::*;
pub use library::*;

/// Any JSON value.
pub type JsonValue = serde_json::Value;
/// A JSON object.
pub type JsonObject = serde_json::Map<String, JsonValue>;

/// A tool record's version: the one tools are written with, and the only one read.
pub const TOOL_SCHEMA_VERSION: i64 = 5;

/// The most tools a library may hold; the tool library format adds its own file size limits.
pub const TOOL_COUNT_LIMIT: usize = 10_000;

/// Which way a tool turns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Handedness {
    Right,
    Left,
}

/// Millimetres and degrees; structure only, so vendor data may be inconsistent.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ToolGeometry {
    pub shank_diameter: Option<f64>,
    pub flute_length: Option<f64>,
    pub overall_length: Option<f64>,
    pub body_length: Option<f64>,
    pub shoulder_length: Option<f64>,
    pub shoulder_diameter: Option<f64>,
    pub tip_diameter: Option<f64>,
    pub tip_length: Option<f64>,
    pub point_angle: Option<f64>,
    /// Resolved Fusion TA is retained unchanged; some engraving libraries use a half-angle.
    pub taper_angle: Option<f64>,
    pub corner_radius: Option<f64>,
    pub assembly_gauge_length: Option<f64>,
    pub number_of_teeth: Option<i64>,
    pub thread_pitch_min: Option<f64>,
    pub thread_pitch_max: Option<f64>,
    pub thread_profile_angle: Option<f64>,
    pub handedness: Option<Handedness>,
    /// The largest cutting diameter (Fusion's DCX), as of a face mill wider above its tip.
    pub max_diameter: Option<f64>,
    /// A face mill's upper radius.
    pub upper_radius: Option<f64>,
    /// A tapered mill's tip: flat, ball or bull nose.
    pub tapered_tip: Option<String>,
    /// A thread mill's tip, such as point.
    pub thread_tip: Option<String>,
    /// Coolant runs through the tool (Fusion's CSP, the ISO 13399 coolant supply property).
    pub coolant_through: Option<bool>,
}

/// Cutting data for one material or operation.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CuttingPreset {
    pub id: String,
    pub name: String,
    pub material: Option<String>,
    pub rpm: Option<f64>,
    pub ramp_rpm: Option<f64>,
    pub feed_rate: Option<f64>,
    pub plunge_feed: Option<f64>,
    pub ramp_feed: Option<f64>,
    pub lead_in_feed: Option<f64>,
    pub lead_out_feed: Option<f64>,
    pub feed_per_tooth: Option<f64>,
    pub feed_per_revolution: Option<f64>,
    pub stepover: Option<f64>,
    pub stepdown: Option<f64>,
    pub use_stepover: Option<bool>,
    pub use_stepdown: Option<bool>,
    pub coolant: Option<String>,
    pub description: Option<String>,
    /// Surface speed in metres per minute.
    pub cutting_speed: Option<f64>,
    /// Degrees.
    pub ramp_angle: Option<f64>,
    pub transition_feed: Option<f64>,
    pub retract_feed: Option<f64>,
    pub use_feed_per_revolution: Option<bool>,
}

/// A holder or shaft segment: a solid of revolution, its height and the diameters at both ends.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ToolSegment {
    pub height: Option<f64>,
    pub upper_diameter: Option<f64>,
    pub lower_diameter: Option<f64>,
}

/// The holder a tool sits in; segments stacked from the bottom up.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ToolHolder {
    pub name: Option<String>,
    pub vendor: Option<String>,
    pub product_id: Option<String>,
    pub product_link: Option<String>,
    pub gauge_length: Option<f64>,
    pub segments: Vec<ToolSegment>,
}

/// The shaft's profile from the shoulder up (Autodesk Fusion's Shaft tab), such as the taper from
/// the flutes to the shank; without segments the shank begins at the shoulder.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ToolShaft {
    pub segments: Vec<ToolSegment>,
}

/// What a post processor writes for the tool.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ToolPostProcess {
    pub number: Option<i64>,
    pub diameter_offset: Option<i64>,
    pub length_offset: Option<i64>,
    pub turret: Option<i64>,
    pub manual_tool_change: Option<bool>,
    pub break_control: Option<bool>,
    pub live_tool: Option<bool>,
    pub comment: Option<String>,
}

/// What a probe's stylus senses: touches along Z only, or in X, Y and Z (a 3D touch probe).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProbeTouch {
    Z,
    Xyz,
}

/// What a probe senses and carries, which decides the probing it can do.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProbeProfile {
    pub touch: ProbeTouch,
    /// Whether it carries a laser pointer, which traces without touching.
    pub pointer: bool,
}

/// The format a tool was imported from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ToolSourceFormat {
    Fusion,
    Native,
    /// What an NC program says of a tool none of the library's fits: kept with the project, not
    /// in the library, until the user adds it there.
    Program,
}

/// Whether `tool` is one an NC program described, kept with the project only.
pub fn is_program_tool(tool: &Tool) -> bool {
    tool.source.as_ref().is_some_and(|source| source.format == ToolSourceFormat::Program)
}

/// The unit of an imported record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ToolSourceUnit {
    Millimeters,
    Inches,
}

/// The record a tool was imported from, kept as provenance in its original units: the app
/// reads nothing from it. Never evaluate its expressions.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ToolSource {
    pub format: ToolSourceFormat,
    pub file_name: Option<String>,
    pub unit: Option<ToolSourceUnit>,
    pub raw: Option<JsonObject>,
}

/// What a tool is, by Autodesk Fusion's tool types (and the V-bit "engraving" and the probe):
/// those the app draws or checks by name, and any other a library gives, kept as it names it.
/// Its text is read loosely ("Bull-Nose_End Mill" is a bull nose end mill, `tool_kind_key`) and
/// written as the type's name.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ToolKind {
    FlatEndMill,
    BallEndMill,
    BullNoseEndMill,
    ChamferMill,
    FaceMill,
    SlotMill,
    RadiusMill,
    DovetailMill,
    TaperedMill,
    TaperedBallEndMill,
    LollipopMill,
    ThreadMill,
    FormMill,
    Engraving,
    Drill,
    CenterDrill,
    SpotDrill,
    CounterBore,
    CounterSink,
    Reamer,
    BoringBar,
    Probe,
    /// Any other type, as its library names it.
    Other(String),
}

impl ToolKind {
    const NAMED: [(ToolKind, &'static str); 22] = [
        (Self::FlatEndMill, "flat end mill"),
        (Self::BallEndMill, "ball end mill"),
        (Self::BullNoseEndMill, "bull nose end mill"),
        (Self::ChamferMill, "chamfer mill"),
        (Self::FaceMill, "face mill"),
        (Self::SlotMill, "slot mill"),
        (Self::RadiusMill, "radius mill"),
        (Self::DovetailMill, "dovetail mill"),
        (Self::TaperedMill, "tapered mill"),
        (Self::TaperedBallEndMill, "tapered ball end mill"),
        (Self::LollipopMill, "lollipop mill"),
        (Self::ThreadMill, "thread mill"),
        (Self::FormMill, "form mill"),
        (Self::Engraving, "engraving"),
        (Self::Drill, "drill"),
        (Self::CenterDrill, "center drill"),
        (Self::SpotDrill, "spot drill"),
        (Self::CounterBore, "counter bore"),
        (Self::CounterSink, "counter sink"),
        (Self::Reamer, "reamer"),
        (Self::BoringBar, "boring bar"),
        (Self::Probe, "probe"),
    ];

    /// The type a text names, compared loosely; any other kept as it is, trimmed.
    pub fn of(text: &str) -> Self {
        let key = tool_kind_key(text);
        Self::NAMED
            .iter()
            .find(|(_, name)| *name == key)
            .map_or_else(|| Self::Other(text.trim_matches(is_space).to_owned()), |(kind, _)| kind.clone())
    }

    /// Its name: Fusion's for its type ("flat end mill"), else the library's.
    pub fn name(&self) -> &str {
        match self {
            Self::Other(name) => name,
            kind => Self::NAMED.iter().find(|(named, _)| named == kind).map_or("", |(_, name)| name),
        }
    }
}

impl Serialize for ToolKind {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.name())
    }
}

impl<'de> Deserialize<'de> for ToolKind {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer).map(|text| Self::of(&text))
    }
}

/// A stored tool. Its shape (`Tool::shape_issues`) deliberately allows physically inconsistent
/// vendor data; `Tool::issues` adds the physical rules.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Tool {
    pub schema_version: i64,
    pub id: String,
    pub name: String,
    pub kind: ToolKind,
    pub diameter: Option<f64>,
    pub flutes: Option<i64>,
    /// A probe's profile, which only a probe may have; None for a probe of unknown profile.
    pub probe: Option<ProbeProfile>,
    pub vendor: Option<String>,
    pub product_id: Option<String>,
    pub product_link: Option<String>,
    /// The vendor's own text for the tool, such as its catalog title.
    pub vendor_description: Option<String>,
    pub material: Option<String>,
    /// The tool material's grade.
    pub grade: Option<String>,
    pub coating: Option<String>,
    pub notes: Option<String>,
    /// A product photo.
    pub image: Option<String>,
    /// A 3D model the tool is drawn with instead of its dimensions: binary glTF (metres, Y up)
    /// with the tip at the origin and the axis along +Y.
    pub model: Option<String>,
    pub geometry: ToolGeometry,
    pub holder: Option<ToolHolder>,
    pub shaft: ToolShaft,
    pub presets: Vec<CuttingPreset>,
    pub post_process: ToolPostProcess,
    pub source: Option<ToolSource>,
}
