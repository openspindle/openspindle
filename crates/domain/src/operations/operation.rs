//! An operation of a setup and where its NC comes from.

use openspindle_machine_contract::Invalid;
use openspindle_machine_contract::primitives::{utf8_byte_length, utf16_length};
use serde::{Deserialize, Serialize};

use crate::design_rules::program_rules::Resolution;
use crate::pcb::operation_data::{OPERATION_DATA_BYTES, PCBOperationData};
use crate::primitives::{
    check, new_id, normalize_text, validate_entity_id, validate_text, validate_tool_number,
};
use crate::probing::strategy::StrategyId;
use crate::probing::tasks::grid::params::GridParams;
use crate::probing::tasks::inspection::params::InspectionParams;
use crate::probing::tasks::origin::params::OriginParams;
use crate::probing::tasks::outline::params::OutlineParams;
use crate::probing::tasks::single_surface::params::SingleSurfaceParams;

/// The most bytes of markers an operation keeps from outside its NC (`FileSource::markers`).
pub const SIDECAR_MARKER_BYTES: usize = 64 * 1024;

const MIB: usize = 1024 * 1024;

/// How many of each an operation and its setup hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OperationLimits {
    pub operations_per_setup: usize,
    /// NC text in UTF-8 bytes (`utf8_byte_length`), as it is stored and exchanged.
    pub nc_bytes: usize,
    /// Parts of one operation's toolpath it keeps suppressed.
    pub suppressed_parts: usize,
}

pub const OPERATION_LIMITS: OperationLimits =
    OperationLimits { operations_per_setup: 100, nc_bytes: 10 * MIB, suppressed_parts: 10_000 };

/// Control characters other than tab, line feed and carriage return.
fn has_nc_control_character(nc: &str) -> bool {
    nc.bytes().any(|code| (code < 32 && code != 9 && code != 10 && code != 13) || code == 127)
}

/// NC text as stored (`NcSchema`): bounded in UTF-8 bytes (the measure storage limits it by),
/// and free of control characters other than whitespace.
pub fn validate_nc(nc: &str) -> Result<(), Invalid> {
    check(
        utf8_byte_length(nc) <= OPERATION_LIMITS.nc_bytes,
        &format!("The NC exceeds the {} MiB limit.", OPERATION_LIMITS.nc_bytes / MIB),
    )?;
    check(!has_nc_control_character(nc), "NC contains unsupported control characters.")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Phase {
    Setup,
    Machining,
    Finish,
}

/// Maps a tool number the operation's own NC selects (`local`) to a number in the setup's
/// tool table (`setup`). `None` on both sides is the implicit tool of NC that selects none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Binding {
    pub local: Option<i64>,
    pub setup: Option<i64>,
}

impl Binding {
    pub fn validate(&self) -> Result<(), Invalid> {
        self.local.map_or(Ok(()), validate_tool_number)?;
        self.setup.map_or(Ok(()), validate_tool_number)
    }
}

/// The source an NC origin names: a Autodesk Fusion document's program.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NcOriginKind {
    Fusion,
}

/// The part of a program an operation is, by the way importing split it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NcOriginPart {
    #[serde(deserialize_with = "crate::primitives::trimmed")]
    pub name: String,
}

/// The spindle speeds and feedrates a CAM operation posted its toolpath with, as the CAM says
/// them: rpm and mm/min, each None where it says none.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Feeds {
    pub spindle_speed: Option<f64>,
    pub ramp_spindle_speed: Option<f64>,
    pub cutting: Option<f64>,
    pub lead_in: Option<f64>,
    pub lead_out: Option<f64>,
    pub transition: Option<f64>,
    pub ramp: Option<f64>,
    pub plunge: Option<f64>,
}

impl Feeds {
    pub fn validate(&self) -> Result<(), Invalid> {
        let values = [
            self.spindle_speed,
            self.ramp_spindle_speed,
            self.cutting,
            self.lead_in,
            self.lead_out,
            self.transition,
            self.ramp,
            self.plunge,
        ];
        check(
            values.iter().flatten().all(|value| value.is_finite() && *value >= 0.0),
            "Expected speeds and feedrates of 0 or more.",
        )
    }
}

/// An operation of a posted CAM program, by its name, and the speeds and feedrates it posted with.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CamOperation {
    pub name: String,
    pub feeds: Feeds,
}

/// Where an operation's NC came from, so that it can be brought up to date from there: a setup
/// of an Autodesk Fusion document sent with Send to OpenSpindle, found again by the document's
/// lineage id and the setup's id in it, and how importing made the operation of it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NcOrigin {
    pub kind: NcOriginKind,
    /// The same for all versions of the document; `None` while it was never saved.
    pub document_id: Option<String>,
    #[serde(deserialize_with = "crate::primitives::trimmed")]
    pub document_name: String,
    /// The setup's id in its document, which saving and reloading keep.
    pub program_id: Option<i64>,
    #[serde(deserialize_with = "crate::primitives::trimmed")]
    pub program_name: String,
    /// The part of the program the operation is, by the way importing split it; `None` for all
    /// of it.
    pub part: Option<NcOriginPart>,
    /// How each design rule's issue was resolved, by rule, which an update resolves alike.
    /// Ordered by rule id, where JS keeps the order they were added in.
    pub resolutions: indexmap::IndexMap<String, Resolution>,
    /// The speeds and feedrates its Fusion operation posted it with; None where Fusion said none
    /// of the operation, or the operation is several of Fusion's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feeds: Option<Feeds>,
}

/// A rule id as resolutions key it: 1 to 64 lower-case letters, digits and dashes.
fn is_rule_key(key: &str) -> bool {
    (1..=64).contains(&key.len())
        && key.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

impl NcOrigin {
    pub fn validate(&self) -> Result<(), Invalid> {
        if let Some(id) = &self.document_id {
            check((1..=500).contains(&utf16_length(id)), "Expected a document id of 1 to 500 characters.")?;
        }
        validate_text(&self.document_name)?;
        if let Some(id) = self.program_id {
            check(id >= 0, "Expected a setup id of at least 0.")?;
        }
        validate_text(&self.program_name)?;
        if let Some(part) = &self.part {
            validate_text(&part.name)?;
        }
        check(self.resolutions.keys().all(|key| is_rule_key(key)), "Expected a rule id.")?;
        check(self.resolutions.len() <= 100, "Too many resolutions.")?;
        self.feeds.as_ref().map_or(Ok(()), Feeds::validate)
    }
}

/// NC from a file, or imported from where it can be updated from (`origin`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileSource {
    pub nc: String,
    /// Whether the program's closing park runs: its park after the last move, such as the Z1's
    /// G28. Off, the operation contributes its NC without it.
    pub park: bool,
    /// Where the NC came from, for NC that can be updated from there; absent for a file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<NcOrigin>,
    /// OpenSpindle's markers that came with the NC outside it, one a line, as the sidecar of
    /// OpenSpindle's Autodesk Fusion post holds them (`sidecar_markers`): read as if they ended the NC
    /// (`marker_lines`), never run. Absent for NC that came without them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub markers: Option<String>,
}

impl FileSource {
    pub fn validate(&self) -> Result<(), Invalid> {
        validate_nc(&self.nc)?;
        check(
            self.markers.as_ref().is_none_or(|markers| markers.len() <= SIDECAR_MARKER_BYTES),
            "An operation's markers are too long.",
        )?;
        self.origin.as_ref().map_or(Ok(()), NcOrigin::validate)
    }
}

/// PCB source and recipe; `nc` is `None` until its toolpath is generated.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PcbSource {
    pub data: PCBOperationData,
    pub nc: Option<String>,
}

impl PcbSource {
    pub fn validate(&self) -> Result<(), Invalid> {
        self.data.validate()?;
        let bytes = serde_json::to_vec(&self.data).map_or(usize::MAX, |json| json.len());
        check(bytes <= OPERATION_DATA_BYTES, "The PCB source exceeds the 8 MiB limit.")?;
        self.nc.as_deref().map_or(Ok(()), validate_nc)
    }
}

/// A probing operation doing a task with its parameters, `params`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProbingSourceOf<P> {
    /// The T number its NC selects the probe by, which its tool binding maps into the setup's
    /// table.
    pub probe: i64,
    pub params: P,
}

impl<P> ProbingSourceOf<P> {
    fn validate_with(&self, params: impl FnOnce(&P) -> Result<(), Invalid>) -> Result<(), Invalid> {
        validate_tool_number(self.probe)?;
        params(&self.params)
    }
}

/// What a probing strategy does, which decides its parameters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ProbingTask {
    Grid,
    SingleSurface,
    Outline,
    Origin,
    /// Measures an edge or a rectangle; sets no work origin.
    Inspection,
}

/// Built-in probing: a strategy and a probe tool, whose NC the machine's method for the
/// strategy writes from these parameters when compiling. The strategy's task decides the
/// parameters: a height grid, a touch-off that sets work Z, an outline traced with a pointer, or
/// a work origin found with a 3D probe.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "task")]
pub enum ProbingSource {
    #[serde(rename = "grid")]
    Grid(ProbingSourceOf<GridParams>),
    #[serde(rename = "single-surface")]
    SingleSurface(ProbingSourceOf<SingleSurfaceParams>),
    #[serde(rename = "outline")]
    Outline(ProbingSourceOf<OutlineParams>),
    #[serde(rename = "origin")]
    Origin(ProbingSourceOf<OriginParams>),
    #[serde(rename = "inspection")]
    Inspection(ProbingSourceOf<InspectionParams>),
}

impl ProbingTask {
    /// Whether a run of it reports one routine's contacts as a job's measurement
    /// (`JobMeasurement::Contacts`): an origin's and an inspection's.
    pub const fn reports_contacts(self) -> bool {
        matches!(self, Self::Origin | Self::Inspection)
    }
}

impl ProbingSource {
    pub fn task(&self) -> ProbingTask {
        match self {
            Self::Grid(_) => ProbingTask::Grid,
            Self::SingleSurface(_) => ProbingTask::SingleSurface,
            Self::Outline(_) => ProbingTask::Outline,
            Self::Origin(_) => ProbingTask::Origin,
            Self::Inspection(_) => ProbingTask::Inspection,
        }
    }

    /// Its strategy: the one of its task, or of an origin and an inspection the one its
    /// parameters keep.
    pub fn strategy(&self) -> StrategyId {
        match self {
            Self::Grid(_) => StrategyId::HeightMap,
            Self::SingleSurface(_) => StrategyId::SingleSurface,
            Self::Outline(_) => StrategyId::OutlineTrace,
            Self::Origin(source) => source.params.strategy.id(),
            Self::Inspection(source) => source.params.strategy.id(),
        }
    }

    /// The T number its NC selects the probe by.
    pub fn probe(&self) -> i64 {
        match self {
            Self::Grid(source) => source.probe,
            Self::SingleSurface(source) => source.probe,
            Self::Outline(source) => source.probe,
            Self::Origin(source) => source.probe,
            Self::Inspection(source) => source.probe,
        }
    }

    pub fn validate(&self) -> Result<(), Invalid> {
        match self {
            Self::Grid(source) => source.validate_with(GridParams::validate),
            Self::SingleSurface(source) => source.validate_with(SingleSurfaceParams::validate),
            Self::Outline(source) => source.validate_with(OutlineParams::validate),
            Self::Origin(source) => source.validate_with(OriginParams::validate),
            Self::Inspection(source) => source.validate_with(InspectionParams::validate),
        }
    }
}

/// What kind of source an operation's NC comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SourceKind {
    File,
    Pcb,
    Probing,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind")]
pub enum OperationSource {
    #[serde(rename = "file")]
    File(FileSource),
    #[serde(rename = "pcb")]
    Pcb(PcbSource),
    #[serde(rename = "probing")]
    Probing(ProbingSource),
}

impl OperationSource {
    pub fn kind(&self) -> SourceKind {
        match self {
            Self::File(_) => SourceKind::File,
            Self::Pcb(_) => SourceKind::Pcb,
            Self::Probing(_) => SourceKind::Probing,
        }
    }

    pub fn validate(&self) -> Result<(), Invalid> {
        match self {
            Self::File(source) => source.validate(),
            Self::Pcb(source) => source.validate(),
            Self::Probing(source) => source.validate(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Operation {
    pub id: String,
    #[serde(deserialize_with = "crate::primitives::trimmed")]
    pub name: String,
    /// Increments on every change; editors save against the revision they read.
    pub revision: i64,
    /// Pause the program before this operation (a program stop the dialect maps).
    pub stop_before: bool,
    /// Kept on its setup but left out of what the setup machines (`active_setup`): its program,
    /// Run, export and their checks. Absent is false.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suppressed: Option<bool>,
    /// The parts of its toolpath it leaves out, each by its middle in program X and Y
    /// (`toolpath_parts`), so it finds them in a toolpath generated again. Absent for none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suppressed_parts: Option<Vec<[f64; 2]>>,
    pub tools: Vec<Binding>,
    pub source: OperationSource,
}

impl Operation {
    pub fn validate(&self) -> Result<(), Invalid> {
        validate_entity_id(&self.id)?;
        validate_text(&self.name)?;
        check(self.revision >= 0, "Expected a revision of at least 0.")?;
        if let Some(parts) = &self.suppressed_parts {
            check(parts.len() <= OPERATION_LIMITS.suppressed_parts, "Too many suppressed parts.")?;
        }
        check(self.tools.len() <= 100, "Too many tool bindings.")?;
        for binding in &self.tools {
            binding.validate()?;
        }
        self.source.validate()
    }
}

/// What a new operation takes other than its defaults (`create_operation`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct OperationOverrides {
    pub id: Option<String>,
    pub stop_before: Option<bool>,
    pub tools: Option<Vec<Binding>>,
}

pub fn create_operation(name: &str, source: OperationSource, overrides: OperationOverrides) -> Operation {
    let name = normalize_text(name);
    Operation {
        id: overrides.id.unwrap_or_else(new_id),
        name: if name.is_empty() { "Operation".to_owned() } else { name },
        revision: 0,
        stop_before: overrides.stop_before.unwrap_or(false),
        suppressed: None,
        suppressed_parts: None,
        tools: overrides.tools.unwrap_or_default(),
        source,
    }
}

/// Every change goes through this so editors can detect conflicting saves: the operation as
/// `patch` changes it, with its id kept and its revision the next.
pub fn revise(operation: &Operation, patch: impl FnOnce(&mut Operation)) -> Operation {
    let mut revised = operation.clone();
    patch(&mut revised);
    revised.id.clone_from(&operation.id);
    revised.revision = operation.revision + 1;
    revised
}
