//! Operations: the domain's operation and its source, the parameters the operation editors show and change, and
//! an operation's read side (its kind, sections, link to Fusion, probing strategy, PCB source).

use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

pub use openspindle_reasons::{
    AgentReason, ApprovalExpiry, FlowReason, FusionReason, ImportReason, LibraryReason, LockReason,
    MachineReason, NotificationReason, ParamIssue, ParamIssueKind, ParamKey, PcbReason, ProgressReason,
    ProjectReason, Reason, ReportReason, Words,
};

use crate::host::PcbRequest;
use crate::machine::Axis;
use crate::{ChoiceTarget, ProbingTask, StrategyId};

/// An operation as the domain keeps it, for adding one (a probing strategy's template, an
/// import's), and its source: its NC, PCB data or probing parameters.
pub use openspindle_domain::operations::operation::{Operation, OperationSource};

/// What an operation machines from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum OperationKind {
    /// An NC program file.
    #[default]
    File,
    /// Gerber and drill files, through pcb2gcode.
    Pcb,
    /// A probing task (grid, touch-off, outline, origin) with a strategy.
    Probing,
}

/// A parameter's value.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "camelCase", deny_unknown_fields)]
pub enum ParamValue {
    /// Unset (an optional parameter left to its default).
    Unset,
    Number(f64),
    Integer(i64),
    Bool(bool),
    Text(String),
    /// One of the parameter's choices, by its value.
    Choice(ChoiceKey),
    /// A point or a size, mm.
    Point([f64; 3]),
    /// Edges of the setup's bodies (`NodeOutline::edges`).
    Edges(Vec<super::composition::GeometryRef>),
    /// Apply: run an action key's action (Fit grid, Center, …); never a stored value.
    Apply,
}

/// What an outline traces: the toolpath's bounds, or edges of the setup.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum OutlineTargetKind {
    Toolpath,
    Edges,
}

/// A choice of a choice parameter, as the editor sends it back: a probing strategy, a library
/// tool, what an outline traces, a corner, axes, a stock side or a rectangle's feature, a corner
/// or edge of the setup, where a start is kept from (the probe position, or a stored anchor), or a
/// PCB option's value.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "camelCase", deny_unknown_fields)]
pub enum ChoiceKey {
    Strategy(StrategyId),
    /// A library tool, by its id.
    Tool(String),
    OutlineTarget(OutlineTargetKind),
    Target(ChoiceTarget),
    Geometry(super::composition::GeometryRef),
    ProbePosition,
    /// A stored anchor, by its id.
    Anchor(String),
    /// A PCB option's value, as pcb2gcode takes it.
    Pcb(String),
}

/// One choice of a choice parameter.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParamChoice {
    pub value: ChoiceKey,
    /// The name of what it chooses, where that is the project's or the machine's own (a library
    /// tool, a stored anchor, an edge or corner of the setup, a strategy); None where the editor
    /// names it by its value.
    #[serde(default)]
    pub name: Option<String>,
    /// A stored anchor at its factory place, not read from the machine.
    #[serde(default)]
    pub factory: bool,
    /// Why it cannot be chosen; None when it can.
    #[serde(default)]
    pub unavailable: Option<String>,
    /// What choosing it changes besides, such as a tool it replaces.
    #[serde(default)]
    pub note: Option<String>,
}

/// One parameter an operation editor shows: written out by the editor in order, found by
/// its key.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OperationParam {
    pub key: ParamKey,
    pub value: ParamValue,
    /// "mm", "mm/min", "°", "%"…
    pub unit: Option<String>,
    /// The axis it is along, whose letter leads its field.
    #[serde(default)]
    pub axis: Option<Axis>,
    pub choices: Vec<ParamChoice>,
    pub min: Option<f64>,
    pub max: Option<f64>,
    /// What the machine's own method does with it, beyond what the parameter is, where it says:
    /// its editor's hint says it after its own.
    #[serde(default)]
    pub note: Option<String>,
    /// Why it cannot be changed now; None when it can.
    pub locked: Option<LockReason>,
    /// A number that may stay empty (`ParamValue::Unset` clears it): a start's height, an
    /// inspection's tolerance.
    #[serde(default)]
    pub optional: bool,
}

/// One section (toolpath) of an operation's program, by its stable id.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SectionOutline {
    pub id: String,
    pub name: String,
    /// How many paths (parts) it has, which can be left out one by one.
    pub paths: u32,
    /// The tool number it uses.
    pub tool: Option<i64>,
}

/// The Fusion setup an operation's program was sent from, for Update from Fusion: its document,
/// and the setup's id (`program_id`) and name (`program_name`) in it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FusionLink {
    pub document_id: Option<String>,
    pub document_name: String,
    pub program_id: Option<i64>,
    pub program_name: String,
    /// The tool or toolpath it was split by, when it was.
    pub part: Option<String>,
    /// The spindle speeds and feedrates its Fusion operation posted it with, where it is one.
    pub feeds: Option<openspindle_domain::operations::operation::Feeds>,
}

/// What Probing offers for a setup: its strategies in order, or why it offers none.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SetupProbing {
    /// Why Probing cannot add an operation to the setup (its machine has no probing, the tool
    /// library no probe); None when it can.
    pub unavailable: Option<String>,
    pub strategies: Vec<ProbingOffer>,
}

/// A probing strategy as Probing offers it for a setup: a user intent with a generic name, the
/// probe it adds the operation with, and why it cannot be picked there.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProbingOffer {
    pub id: StrategyId,
    pub name: String,
    pub description: String,
    pub task: ProbingTask,
    /// The strategy picture's key, when it has one.
    pub picture: Option<String>,
    /// The library probe it adds the operation with, else the first that can perform it (its
    /// picture shows that probe).
    pub tool: Option<String>,
    /// What adding changes besides, such as a tool it replaces in the setup's table.
    pub note: Option<String>,
    /// Why it cannot be picked for the setup; None when it can.
    pub unavailable: Option<String>,
    /// Whether it runs interactively (`FlowSubject::Strategy`), as the engine builds its flow.
    #[serde(default)]
    pub interactive: bool,
    /// Why it cannot run interactively on the setup; None when it can. An inspection's run sends
    /// each touch on its own, so it runs where a job could not (`unavailable`).
    #[serde(default)]
    pub run_unavailable: Option<String>,
}

/// Which strategy picture: a strategy on a machine definition's machine, probing with a library tool of a
/// diameter (micrometres), as the picture shows it, and which of its variants (an interactive
/// flow's choice, such as the corner a corner strategy finds); None for the strategy as it is.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct StrategyPictureKey {
    pub definition: String,
    pub strategy: StrategyId,
    pub tool: String,
    pub diameter_um: Option<i64>,
    #[serde(default)]
    pub variant: Option<ChoiceTarget>,
}

/// A solid of a strategy's scene, in its work coordinates, mm.
#[derive(Clone, Debug, PartialEq)]
pub enum ScenePart {
    Box {
        min: [f64; 3],
        max: [f64; 3],
    },
    /// A box with a round hole down from its top to `floor`.
    Bore {
        min: [f64; 3],
        max: [f64; 3],
        center: [f64; 2],
        radius: f64,
        floor: f64,
    },
    Cylinder {
        center: [f64; 2],
        radius: f64,
        bottom: f64,
        top: f64,
    },
}

/// Where the probe touches a surface, and the way that surface faces, towards the probe.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SceneTouch {
    pub point: [f64; 3],
    pub normal: [f64; 3],
}

/// One move of the probe, and whether it searches for a touch or travels fast.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SceneMove {
    pub start: [f64; 3],
    pub end: [f64; 3],
    pub probing: bool,
    pub rapid: bool,
}

/// What a strategy's picture shows: the moves its machine's firmware makes for it on a sample
/// setup, from where the probe starts, where they touch, the probe's tip and what it probes, all
/// in the sample's work coordinates.
#[derive(Clone, Debug, PartialEq)]
pub struct StrategyScene {
    /// Its moves from where its routine starts, cut to a height over the stock.
    pub moves: Vec<SceneMove>,
    /// Each touch's search alone, from where it begins (or from the probe's start, when it runs
    /// on from there) to where it touches.
    pub searches: Vec<SceneMove>,
    pub touches: Vec<SceneTouch>,
    /// Where the probe's tip is as it starts.
    pub tip: [f64; 3],
    pub parts: Vec<ScenePart>,
}

/// Where a file an operation keeps was loaded from (`FileLink`), to read it again.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FileLink {
    pub path: PathBuf,
    /// When it was last changed, ms since the Unix epoch.
    pub modified_at: f64,
}

/// A Gerber or drill file for a PCB operation, as read.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PcbSource {
    pub name: String,
    pub bytes: Arc<[u8]>,
    /// Where it was read from; None for a file not on disk.
    #[serde(default)]
    pub link: Option<FileLink>,
}

impl std::fmt::Debug for PcbSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PcbSource")
            .field("name", &self.name)
            .field("bytes", &self.bytes.len())
            .field("link", &self.link)
            .finish()
    }
}

/// A change to a PCB operation's source or recipe (`Edit::PcbSet`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "camelCase", deny_unknown_fields)]
pub enum PcbChange {
    /// What it makes (`PcbOutline::kinds`); it waits for a tool again.
    Kind(String),
    /// One of its settings (`PcbOutline::params`).
    Value { key: ParamKey, value: ParamValue },
    /// The library tool, and the cutting preset it takes its values from (None keeps the current
    /// values).
    Tool { tool: String, preset: Option<String> },
    /// Another file in place of its own, keeping the operation.
    File(PcbSource),
    /// Clears a refused generation, so it is generated again.
    Retry,
}

/// A PCB operation's source and recipe, as its editor shows them.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PcbOutline {
    pub file_name: String,
    /// "Gerber" or "Excellon".
    pub file_type: String,
    /// Its size in KB, at least 1.
    pub file_kb: u64,
    pub link: Option<FileLink>,
    /// The SHA-256 of the kept file (hex), to compare with the linked file; empty when unlinked.
    pub sha256: String,
    /// What it makes, "" until chosen ("mill-drill" for Mill drill).
    pub kind: String,
    /// What its file can make, labelled.
    pub kinds: Vec<ParamChoice>,
    /// Its kind is chosen: its tool and settings show.
    pub group: bool,
    /// The library tool's id.
    pub tool: Option<String>,
    /// The tool kinds its tool chooser opens on.
    pub recommended_kinds: Vec<String>,
    /// Its settings in the editor's order, with the values it generates with.
    pub params: Vec<OperationParam>,
    /// The cutting values it still needs.
    pub missing: Vec<ParamKey>,
    pub generation_error: Option<Reason>,
    /// It has no program yet.
    pub pending: bool,
    /// What to convert, when it can be generated and its program is not of its recipe.
    #[serde(skip)]
    pub request: Option<PcbRequest>,
}
