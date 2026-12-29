//! The project ports: the workspace document as an opaque memento, the edits that change it, the
//! outline the presentation reads, and opening and saving projects.
//!
//! Frames: table coordinates are millimetres, Z up, as the domain keeps a setup's assembly. Model
//! placements and bounds are in the decoded model frame: millimetres, Z up, after the scene's
//! glTF wrap (glTF metres and Y up are converted when the model is decoded).
//!
//! This file holds the document, the `Edit` enum and the outline's frame; the payloads and the
//! outline's parts of each area (setup, stock, tools, fixtures, operations, rules, setups) are
//! in files of their own.

use std::any::Any;
use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Deserializer, Serialize};

use crate::BoxFuture;
use crate::machine::{GridSize, HeightMap, HeightMapAnalysis};
use crate::toolpath::ToolpathData;
use crate::{InspectionRun, ProbingTask, ProjectView, StrategyId};

pub mod composition;
pub mod definitions;
pub mod interactive;
pub mod operations;
pub mod rules;
pub mod setup;
pub mod setups;
pub mod tools;

pub use composition::{BoundingBox, Frame3};
pub use definitions::{
    AnchorNotes, DefinitionAnchor, DefinitionJogOutline, GlossaryEntryOutline, GlossarySupport,
    MachineDefinitionOutline,
};
pub use interactive::{
    FlowChoice, FlowDraft, FlowResultKind, FlowRunMode, FlowSubject, FlowTool, INTERACTIVE_NOT_AVAILABLE,
    InteractiveProgram, InteractiveSpec,
};
pub use operations::{
    AgentReason, ApprovalExpiry, ChoiceKey, FileLink, FlowReason, FusionLink, FusionReason, ImportReason,
    LibraryReason, LockReason, MachineReason, NotificationReason, Operation, OperationKind, OperationParam,
    OperationSource, OutlineTargetKind, ParamChoice, ParamIssue, ParamIssueKind, ParamKey, ParamValue,
    PcbChange, PcbOutline, PcbReason, PcbSource, ProbingOffer, ProgressReason, ProjectReason, Reason,
    ReportReason, SceneMove, ScenePart, SceneTouch, SectionOutline, SetupProbing, StrategyPictureKey,
    StrategyScene, Words,
};
pub use rules::{RuleLimit, RuleOutline, RuleSetting, RuleSettings, RuleSeverity};
pub use setup::{AnchorOutline, AssemblyOutline, PartModel, Profiles, SetupPatch};
pub use setups::{Group, Setup, SetupNoticeOutline};
pub use tools::{
    CuttingPreset, Handedness, ProbeProfile, ProbeTouch, SetupToolOutline, Tool, ToolBinding, ToolGeometry,
    ToolHolder, ToolKind, ToolNumberBinding, ToolPostProcess, ToolSegment, ToolShaft, ToolSource,
    ToolSourceFormat, ToolSourceUnit,
};

/// A field that may be absent (`None`), null (`Some(None)`) or a value, as the domain's patches
/// tell them apart.
pub(crate) fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<Option<Option<T>>, D::Error> {
    Option::<T>::deserialize(deserializer).map(Some)
}

macro_rules! id_type {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Clone, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(pub String);

        impl $name {
            pub fn new(id: impl Into<String>) -> Self {
                Self(id.into())
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}

id_type!(
    /// A setup's id, unique within its workspace.
    SetupId
);
id_type!(
    /// An operation's id, unique within its setup.
    OperationId
);
id_type!(
    /// A saved position's id, unique within its workspace.
    SavedPositionId
);

// ---------------------------------------------------------------------------------------------
// Document

/// What a workspace engine keeps a document as. Any `Send + Sync` value is one.
pub trait DocState: Any + Send + Sync {
    fn as_any(&self) -> &dyn Any;
}

impl<T: Any + Send + Sync> DocState for T {
    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// The workspace as a memento: opaque to the app, which keeps it, compares it by identity and
/// hands it back to the engine that made it. Cloning shares it.
#[derive(Clone)]
pub struct WorkspaceDoc(Arc<dyn DocState>);

impl WorkspaceDoc {
    pub fn new(state: impl DocState) -> Self {
        Self(Arc::new(state))
    }

    /// A document from state already behind an `Arc`, without copying it.
    pub fn from_arc<T: DocState>(state: Arc<T>) -> Self {
        Self(state)
    }

    /// Whether both are the same document (pointer identity, not equality).
    pub fn same(&self, other: &Self) -> bool {
        // Compare data pointers only: vtable pointers of the same type may differ between
        // codegen units.
        std::ptr::addr_eq(Arc::as_ptr(&self.0), Arc::as_ptr(&other.0))
    }

    /// The engine's own state, when the document is of type `T`.
    pub fn downcast<T: 'static>(&self) -> Option<&T> {
        // Through the trait object: the blanket impl would otherwise take the `Arc` itself.
        DocState::as_any(&*self.0).downcast_ref::<T>()
    }
}

impl fmt::Debug for WorkspaceDoc {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "WorkspaceDoc({:p})", Arc::as_ptr(&self.0))
    }
}

// ---------------------------------------------------------------------------------------------
// Edits

/// Something on a setup the views can show or hide (hiding is view state, not the document's).
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub enum ItemRef {
    Operation {
        setup: SetupId,
        operation: OperationId,
    },
    /// A section (toolpath) of an operation, by its stable id.
    Section {
        setup: SetupId,
        operation: OperationId,
        section: String,
    },
    /// A named group of sections.
    Group {
        setup: SetupId,
        group: String,
    },
    /// A path (part) of an operation's toolpath, by its index among the operation's parts.
    Path {
        setup: SetupId,
        operation: OperationId,
        index: u32,
    },
    /// A position of the project's Coordinates, shown on the setup's bed (the selected setup's,
    /// as the stock is selected on it).
    Coordinate {
        setup: SetupId,
        coordinate: CoordinateItem,
    },
    /// One of the setup's folders in the tree, selected as itself.
    Folder {
        setup: SetupId,
        folder: SetupFolder,
    },
    /// A node of the setup's assembly: the machine, an occurrence, or a node of an occurrence's model.
    Node {
        setup: SetupId,
        node: composition::NodeRef,
    },
    /// A named point of a node of the setup's assembly.
    Point {
        setup: SetupId,
        point: composition::GeometryRef,
    },
}

/// A folder of a setup in the tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SetupFolder {
    /// Its Models: the machine and the occurrences on it.
    Models,
    Operations,
}

/// Which of the project's Coordinates: one the machine reports, or one the project keeps.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", content = "id", rename_all = "camelCase", deny_unknown_fields)]
pub enum CoordinateItem {
    /// Where the machine is.
    Machine,
    /// Where the machine keeps work offset (G54).
    WorkOffset,
    /// The setup's work origin, where the project puts it.
    WorkOrigin,
    /// One of the machine's anchors, by its id.
    Anchor(String),
    /// A position the project saved, by its id.
    Saved(SavedPositionId),
}

impl ItemRef {
    /// The root of the occurrence `id` of `setup`'s composition.
    pub fn of_use(plate: &SetupId, id: &composition::NodeId) -> Self {
        Self::Node { setup: plate.clone(), node: composition::NodeRef::root(id) }
    }

    pub fn setup(&self) -> &SetupId {
        match self {
            Self::Operation { setup: plate, .. }
            | Self::Section { setup: plate, .. }
            | Self::Group { setup: plate, .. }
            | Self::Path { setup: plate, .. }
            | Self::Coordinate { setup: plate, .. }
            | Self::Folder { setup: plate, .. }
            | Self::Node { setup: plate, .. }
            | Self::Point { setup: plate, .. } => plate,
        }
    }
}

/// A domain command as is: an import's batch, which only the app applies.
pub use openspindle_domain::workspace::workspace::WorkspaceCommand;

/// A change to the workspace: one for each domain `WorkspaceCommand` the UI makes. The app's
/// command table gives each its dotted id.
///
/// Payloads are typed where the UI makes them (patches, numbers, ids, tools, rule settings).
/// Whole domain records (a setup, an operation, its source, an import's command) are the domain's
/// own types: the UI gets them from a read-side DTO (the outline, a catalogue, an import plan) and
/// hands them back unchanged.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    content = "value",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum Edit {
    /// `setup.select`. Changes no undo step (`same_for_undo`).
    SelectSetup(Option<SetupId>),
    /// `setup.rename`. An empty name removes the setup's own: it shows as "Setup N" again.
    RenameSetup { setup: SetupId, name: String },
    /// `operation.rename`.
    RenameOperation { setup: SetupId, operation: OperationId, name: String },
    /// `operation.suppress`: leaves the operation out of what its setup machines, or back in.
    SuppressOperation { setup: SetupId, operation: OperationId, suppressed: bool },

    // Setups
    /// `setups.add`: adds setups (from an import, a duplicate, Probe anchor), selecting the
    /// first when `select`.
    SetupsAdd {
        setups: Vec<Setup>,
        #[serde(default)]
        select: bool,
    },
    /// `setup.keep`: the empty starter setup stays as a setup of the user's own.
    SetupKeep { setup: SetupId },
    /// `setup.remove`.
    SetupRemove { setup: SetupId },
    /// `setup.move`: puts the setup where `target` is.
    SetupMove { setup: SetupId, target: SetupId },
    /// `setup.setup`: changes the setup's fields the patch has.
    SetupAssists { setup: SetupId, patch: Box<SetupPatch> },
    /// `setup.stock.remove`: the setup without its stock.
    SetupStockRemove { setup: SetupId },
    /// `project.model`: a model of the project's (a stock's, a part's) changed by `edit`.
    ProjectModel { model: String, edit: Box<super::composition::ModelEdit> },
    /// `setup.partModel`: the setup's part set by hand from a model, which becomes the
    /// project's, placed by its bottom-front-left corner on the stock's (on the bed's table
    /// origin without stock). None is `setup.part` without one: the setup places no part.
    SetupPart { setup: SetupId, model: Option<PartModel> },
    /// `setup.dismissNotice`.
    SetupDismissNotice { setup: SetupId, notice: String },
    /// `groups.set`: the setup's named groups of sections.
    GroupsSet { setup: SetupId, groups: Vec<Group> },

    // Occurrences
    /// `setup.occurrence`: an edit of the setup's occurrences (the machine's, its fixtures', the stock's, the
    /// part's, the work origin's): add, mount, joint, pose, flags or remove.
    Occurrence {
        setup: SetupId,
        edit: Box<composition::OccurrenceEdit>,
        /// The Models library's model an occurrence added is of, which the project then keeps.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<Box<composition::Model>>,
    },
    /// `setup.machine`: the setup set up on the machine model `model`, which the project keeps.
    SetupMachine { setup: SetupId, model: Box<composition::Model> },
    /// `models.put`: models the project keeps take these, of their ids (a model edited in the
    /// Models library): every setup that uses one follows.
    ModelsPut { models: Vec<composition::Model> },

    // Operations
    /// `operation.add`, at `index` (the end when None), with library tools meant for its own
    /// tool numbers.
    OperationAdd {
        setup: SetupId,
        operation: Box<Operation>,
        #[serde(default)]
        preferred_tools: Vec<ToolBinding>,
        #[serde(default)]
        index: Option<u32>,
    },
    /// `operation.remove`.
    OperationRemove { setup: SetupId, operation: OperationId },
    /// A copy of the operation right after it, as `copy` (a new id the caller makes, so it can
    /// select it), named "… copy", with the library tools it has: the domain's `operation.add`.
    OperationDuplicate { setup: SetupId, operation: OperationId, copy: OperationId },
    /// Moves the operation to the end of another setup, with the library tools it has: the
    /// domain's `batch` of `operation.remove` and `operation.add`.
    OperationMoveToSetup { setup: SetupId, operation: OperationId, to_plate: SetupId },
    /// `operation.move`: to `index` among the setup's operations.
    OperationMove { setup: SetupId, operation: OperationId, index: u32 },
    /// `operation.stopBefore`: pauses the program before the operation.
    OperationStopBefore { setup: SetupId, operation: OperationId, stop_before: bool },
    /// `operation.suppressParts`: the parts of its toolpath it leaves out, by their middles in
    /// program X and Y.
    OperationSuppressParts { setup: SetupId, operation: OperationId, points: Vec<[f64; 2]> },
    /// `operation.source`: the operation's source as a whole (an NC file read again, Update
    /// from Fusion), refused unless it is still at `expected_revision` when given.
    OperationSource {
        setup: SetupId,
        operation: OperationId,
        source: Box<OperationSource>,
        #[serde(default)]
        expected_revision: Option<i64>,
    },
    /// One of the operation's parameters, as the outline lists them (`OperationParam`): the
    /// adapter turns it into `operation.source`. Refused unless the operation is still at
    /// `expected_revision` when given.
    OperationParam {
        setup: SetupId,
        operation: OperationId,
        key: ParamKey,
        value: ParamValue,
        #[serde(default)]
        expected_revision: Option<i64>,
    },
    /// `operation.tools`: library tools for the operation's own tool numbers.
    OperationTools { setup: SetupId, operation: OperationId, tools: Vec<ToolBinding> },
    /// A new probing operation of `strategy` at the end of the setup, with the probe Probing
    /// picks for it, as `operation` (an id the caller makes, so it can select it): the domain's
    /// `operation.add`, and `operation.tools` where the probe takes over a table entry.
    ProbingAdd { setup: SetupId, strategy: StrategyId, operation: OperationId },
    /// One pending PCB operation for each file recognised as copper, mask, outline or drill, on
    /// the setup (or a new setup in place of the empty starter one, or when None); refused when
    /// none is.
    PcbAdd { setup: Option<SetupId>, files: Vec<PcbSource> },
    /// A change to a PCB operation (`operation.source`, renamed after its file and kind), refused
    /// unless it is still at `expected_revision` when given.
    PcbSet {
        setup: SetupId,
        operation: OperationId,
        change: PcbChange,
        #[serde(default)]
        expected_revision: Option<i64>,
    },
    /// What pcb2gcode made of a PCB operation at `expected_revision`: its program (saved with its
    /// recipe and tool), or why not (it stays pending). The app sends it; no undo step.
    PcbGenerated {
        setup: SetupId,
        operation: OperationId,
        expected_revision: i64,
        result: Result<Arc<str>, String>,
    },

    // Tools
    /// `tool.assign`: the library tool (None for none) for one of the setup's tool numbers.
    ToolAssign { setup: SetupId, number: Option<i64>, tool: Option<String> },
    /// `tool.renumber`.
    ToolRenumber { setup: SetupId, from: i64, to: i64 },

    // Libraries and settings
    /// `library.tools`: the project's tool library, and its default tool when given (an inner
    /// None clears it).
    LibraryTools {
        tools: Vec<Tool>,
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        default_tool: Option<Option<String>>,
    },
    /// `ruleSettings.set`.
    RuleSettingsSet { settings: RuleSettings },
    /// `heightMap.store`: keeps the machine's height map in the project.
    HeightMapStore { map: HeightMap },

    // Machine sync
    /// `toolSetter.follow`: what the tool setter of a device (`device`, its machine id) measured
    /// for the tool in its spindle, which setups on that device follow.
    ToolSetterFollow { device: String, reading: crate::machine::ToolSetterReading },
    /// `anchors.follow`: the anchors a device (`device`, its machine id) has, as read from it,
    /// which setups on that device put their table's origin at the first of.
    AnchorsFollow { device: String, read: crate::machine::AnchorConfiguration },
    /// `setups.machine`: the project's machine: its device (None for none), which every setup on
    /// that device, or on none, is set up for, each on the machine model it is on.
    SetupsMachine { device: Option<String> },

    // Saved positions
    /// `savedPosition.add`: keeps `machine` under `name` as `position` (an id the caller makes).
    SavedPositionAdd {
        position: SavedPositionId,
        name: String,
        machine: [f64; 3],
        #[serde(default)]
        device: Option<String>,
        source: PositionSource,
    },
    /// `savedPosition.rename`.
    SavedPositionRename { position: SavedPositionId, name: String },
    /// `savedPosition.remove`.
    SavedPositionRemove { position: SavedPositionId },

    /// `workspace.command`: a domain command as the planner built it (an import's batch),
    /// applied unchanged. Only the app sends it.
    Command(Box<WorkspaceCommand>),

    /// `edit.batch` (the domain's `batch`): every edit in order, or none: the first refusal
    /// refuses the batch.
    Batch { edits: Vec<Edit> },
}

impl Edit {
    /// The setup it changes, for edits of one setup.
    pub fn setup(&self) -> Option<&SetupId> {
        match self {
            Self::SelectSetup(plate) => plate.as_ref(),
            Self::RenameSetup { setup: plate, .. }
            | Self::RenameOperation { setup: plate, .. }
            | Self::SuppressOperation { setup: plate, .. }
            | Self::SetupKeep { setup: plate }
            | Self::SetupRemove { setup: plate }
            | Self::SetupMove { setup: plate, .. }
            | Self::SetupAssists { setup: plate, .. }
            | Self::SetupPart { setup: plate, .. }
            | Self::SetupDismissNotice { setup: plate, .. }
            | Self::GroupsSet { setup: plate, .. }
            | Self::Occurrence { setup: plate, .. }
            | Self::SetupMachine { setup: plate, .. }
            | Self::OperationAdd { setup: plate, .. }
            | Self::OperationRemove { setup: plate, .. }
            | Self::OperationDuplicate { setup: plate, .. }
            | Self::OperationMoveToSetup { setup: plate, .. }
            | Self::OperationMove { setup: plate, .. }
            | Self::OperationStopBefore { setup: plate, .. }
            | Self::OperationSuppressParts { setup: plate, .. }
            | Self::OperationSource { setup: plate, .. }
            | Self::OperationParam { setup: plate, .. }
            | Self::OperationTools { setup: plate, .. }
            | Self::ProbingAdd { setup: plate, .. }
            | Self::PcbSet { setup: plate, .. }
            | Self::PcbGenerated { setup: plate, .. }
            | Self::ToolAssign { setup: plate, .. }
            | Self::ToolRenumber { setup: plate, .. }
            | Self::SetupStockRemove { setup: plate } => Some(plate),
            Self::PcbAdd { setup: plate, .. } => plate.as_ref(),
            Self::SetupsAdd { .. }
            | Self::ProjectModel { .. }
            | Self::ModelsPut { .. }
            | Self::LibraryTools { .. }
            | Self::RuleSettingsSet { .. }
            | Self::HeightMapStore { .. }
            | Self::ToolSetterFollow { .. }
            | Self::AnchorsFollow { .. }
            | Self::SetupsMachine { .. }
            | Self::SavedPositionAdd { .. }
            | Self::SavedPositionRename { .. }
            | Self::SavedPositionRemove { .. }
            | Self::Command(_)
            | Self::Batch { .. } => None,
        }
    }
}

/// Where a saved position came from.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
pub enum PositionSource {
    /// What probing on a setup found: an operation's, in a job or run interactively, or a
    /// strategy's run, which has none.
    Probed {
        setup: SetupId,
        operation: Option<OperationId>,
    },
    Manual,
}

/// Why an engine did not apply an edit: a message for the user, never a failure.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
#[error("{reason:?}")]
pub struct Refusal {
    pub reason: Reason,
}

impl Refusal {
    pub fn new(reason: impl Into<Reason>) -> Self {
        Self { reason: reason.into() }
    }
}

// ---------------------------------------------------------------------------------------------
// Outline

/// An sRGB colour, 8 bits per channel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Rgb(pub [u8; 3]);

impl Rgb {
    /// From `0xRRGGBB`.
    pub const fn hex(rgb: u32) -> Self {
        Self([(rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8])
    }
}

/// How a surface is drawn: physically based, metallic-roughness, with a clearcoat and emission
/// (a `Material` as drawn).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Finish {
    pub color: Rgb,
    pub metalness: f32,
    pub roughness: f32,
    /// 1 is opaque.
    pub opacity: f32,
    /// How strong the clear layer over it is, 0 for none.
    pub clearcoat: f32,
    pub clearcoat_roughness: f32,
    /// The light it gives off; black for none.
    pub emission: Rgb,
}

impl Default for Finish {
    /// Opaque, matte mid grey.
    fn default() -> Self {
        Self::matte(Rgb([128, 128, 128]), 1.0)
    }
}

impl Finish {
    /// An opaque, non-metallic finish of `color`.
    pub const fn matte(color: Rgb, roughness: f32) -> Self {
        Self::of(color, 0.0, roughness)
    }

    /// An opaque finish of `color`, as metallic and rough as said, without clearcoat or emission.
    pub const fn of(color: Rgb, metalness: f32, roughness: f32) -> Self {
        Self {
            color,
            metalness,
            roughness,
            opacity: 1.0,
            clearcoat: 0.0,
            clearcoat_roughness: 0.0,
            emission: Rgb([0, 0, 0]),
        }
    }

    /// How `model` is drawn: in its material, one of its own or of `library`; None for a model of
    /// no material, or of one not found, drawn in its meshes' own colours.
    pub fn model(model: &composition::Model, library: Option<&composition::MaterialLibrary>) -> Option<Self> {
        let material = match model.appearance.as_ref()? {
            composition::MaterialRef::Model(id) => model.own_material(id),
            composition::MaterialRef::Library(id) => library.and_then(|library| library.material(id)),
        };
        material.map(Self::material)
    }

    /// How `material` is drawn.
    pub fn material(material: &composition::Material) -> Self {
        let rgb = |color: &str| Rgb(openspindle_domain::materials::material::rgb(color).unwrap_or([0, 0, 0]));
        Self {
            color: rgb(&material.color),
            metalness: material.metallic as f32,
            roughness: material.roughness as f32,
            opacity: material.opacity as f32,
            clearcoat: material.clearcoat as f32,
            clearcoat_roughness: material.clearcoat_roughness as f32,
            emission: rgb(&material.emission),
        }
    }
}

/// An operation of a setup, in machining order.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct OperationOutline {
    pub id: OperationId,
    pub name: String,
    /// Left out of what the setup machines.
    pub suppressed: bool,
    pub kind: OperationKind,
    /// A probing operation's task and strategy.
    pub task: Option<ProbingTask>,
    pub strategy: Option<StrategyId>,
    /// The program pauses before it.
    pub stop_before: bool,
    /// Rises with every change; editors save against the revision they read.
    pub revision: i64,
    /// The machine parks after it.
    pub park: bool,
    /// The file its program came from, when it came from one.
    pub file_name: Option<String>,
    pub fusion: Option<FusionLink>,
    /// Its own tool numbers and the setup's T numbers they run as.
    pub tools: Vec<ToolNumberBinding>,
    pub sections: Vec<SectionOutline>,
    /// The parts of its toolpath it leaves out, by their middles in program X and Y.
    pub suppressed_parts: Vec<[f64; 2]>,
    /// What its editor shows, in the editor's order.
    pub params: Vec<OperationParam>,
    /// A PCB operation's source and recipe; None for other operations.
    pub pcb: Option<PcbOutline>,
    /// What a start picked in the 3D view snaps to, for a probing operation of the selected
    /// setup; empty for others.
    #[serde(default)]
    pub snap_points: Vec<SnapPointOutline>,
    /// What its probing can be picked to probe in the 3D view, for a probing operation of the
    /// selected setup that names what it probes: its `origin.reference` choices, in their order,
    /// where they are; empty for others.
    #[serde(default)]
    pub datum_targets: Vec<DatumTargetOutline>,
    /// Why the probe's start cannot be picked in the 3D view; None where it can, or where the
    /// operation has no picked start.
    #[serde(default)]
    pub pick_start: Option<String>,
}

/// A corner, edge or face of the stock or part a probing can probe, where it is.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DatumTargetOutline {
    /// Its choice's value (`ParamKey::OriginDatum`).
    pub value: ChoiceKey,
    /// "Stock · front-left corner".
    pub label: String,
    /// Table coordinates, mm: where the probing sets work offset.
    pub position: [f64; 3],
    /// An edge's two ends, table coordinates.
    pub edge: Option<[[f64; 3]; 2]>,
}

/// A point a probing start can be picked on: an outside or inside corner, a hole or a centre.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SnapPointOutline {
    /// Unique on the setup.
    pub key: String,
    /// "Stock · back-right corner".
    pub label: String,
    /// Table coordinates, mm: on the top of what it is on.
    pub position: [f64; 3],
    /// The occurrence it is on, which hiding the occurrence hides it with.
    pub owner: composition::NodeId,
}

impl OperationOutline {
    /// The name the tree shows: a program file's name without its extension ("Top copper.nc"
    /// is "Top copper").
    pub fn label(&self) -> &str {
        match self.name.rsplit_once('.') {
            Some((stem, ext))
                if !stem.is_empty() && !ext.is_empty() && ext.chars().all(char::is_alphanumeric) =>
            {
                stem
            }
            _ => &self.name,
        }
    }
}

/// What the presentation needs of a setup to list it and build its scene, without knowing the
/// machine it is set up on.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SetupOutline {
    pub id: SetupId,
    /// Its own name, else "Setup N".
    pub label: String,
    /// Its own name; empty when it has none.
    pub name: String,
    /// The model its stock occurrence is of: its name, its box, its physical material and how it is
    /// drawn; None without stock.
    pub stock: Option<super::composition::Model>,
    /// Its work coordinate system as its composition places it, in table coordinates: toolpaths are
    /// in work coordinates from it. None where the composition cannot place it.
    #[serde(default)]
    pub wcs: Option<Frame3>,
    pub operations: Vec<OperationOutline>,
    pub assembly: AssemblyOutline,
    /// Its tool table, by T number.
    pub tools: Vec<SetupToolOutline>,
    pub groups: Vec<Group>,
    pub notices: Vec<SetupNoticeOutline>,
    /// The machine definition it is set up on (`Outline::definitions`); None for a machine no machine definition has.
    pub definition: Option<String>,
    /// Its machine's table, whose Origin a model added to it goes on; None for a machine no machine definition
    /// has.
    pub table: Option<composition::NodeRef>,
    /// Its machine's bed, which boards and fixtures rest on; None for a machine no machine definition has.
    pub bed: Option<composition::NodeRef>,
    /// The empty starter setup, which setups added later replace unless it is kept.
    pub example: bool,
    /// What Probing offers for it: why it offers nothing, for every setup; its strategies, for the
    /// selected setup only.
    #[serde(default)]
    pub probing: SetupProbing,
    /// The camera its machine's machine definition mounts; None when the machine definition has none.
    pub camera: Option<MachineCameraOutline>,
}

impl SetupOutline {
    /// The root node of its occurrence `id`, where its composition places it.
    pub fn use_node(&self, id: &str) -> Option<&composition::NodeOutline> {
        self.assembly.root.as_ref()?.find(&composition::NodeRef::root(&composition::NodeId::new(id)))
    }

    /// The root node of the occurrence a role of its setup names, where its composition places it.
    fn role_node(&self, role: Option<&composition::NodeId>) -> Option<&composition::NodeOutline> {
        self.assembly.root.as_ref()?.find(&composition::NodeRef::root(role?))
    }

    /// Its part's occurrence, where it places a part.
    pub fn part(&self) -> Option<&composition::NodeOutline> {
        self.role_node(self.assembly.part.as_ref())
    }

    /// The edges of its occurrences' tops a pick can name (`NodeOutline::edges`), in the tree's order.
    pub fn edges(&self) -> Vec<&composition::EdgeOutline> {
        let Some(root) = self.assembly.root.as_ref() else { return Vec::new() };
        let mut found = Vec::new();
        fn walk<'a>(node: &'a composition::NodeOutline, found: &mut Vec<&'a composition::EdgeOutline>) {
            found.extend(&node.edges);
            for child in &node.children {
                walk(child, found);
            }
        }
        walk(root, &mut found);
        found
    }

    /// Whether the occurrence `id` is its setup's machine's, the root.
    pub fn is_machine(&self, id: &composition::NodeId) -> bool {
        self.assembly.root.as_ref().is_some_and(|root| root.node.occurrence == *id)
    }

    /// Its work origin's occurrence.
    pub fn wcs_node(&self) -> Option<&composition::NodeOutline> {
        self.role_node(self.assembly.wcs.as_ref())
    }

    /// Its stock's occurrence.
    pub fn stock_node(&self) -> Option<&composition::NodeOutline> {
        self.role_node(self.assembly.stock.as_ref())
    }

    /// What a relation of the occurrence `except` can name (`NodeOutline::relation_points`), with the
    /// box points of its stock and its part.
    pub fn relation_points(&self, except: &composition::NodeId) -> Vec<composition::RelationPoint> {
        let Some(root) = self.assembly.root.as_ref() else { return Vec::new() };
        let boxed: Vec<&composition::NodeId> =
            [&self.assembly.stock, &self.assembly.part].into_iter().flatten().collect();
        root.relation_points(except, &boxed)
    }

    /// Whether its stock's occurrence is the occurrence `id`.
    pub fn is_stock(&self, id: &composition::NodeId) -> bool {
        self.assembly.stock.as_ref() == Some(id)
    }

    /// Whether its part's occurrence is the occurrence `id`.
    pub fn is_part(&self, id: &composition::NodeId) -> bool {
        self.assembly.part.as_ref() == Some(id)
    }

    /// Whether its work origin's occurrence is the occurrence `id`.
    pub fn is_wcs(&self, id: &composition::NodeId) -> bool {
        self.assembly.wcs.as_ref() == Some(id)
    }

    /// Its fixtures' occurrences.
    pub fn fixtures(&self) -> Vec<&composition::NodeOutline> {
        self.assembly.root.as_ref().map(|root| root.fixtures()).unwrap_or_default()
    }
}

/// A camera fixed to the machine's frame (the machine definition's `MachineCamera`): where its lens is and the
/// point it looks at, in table coordinates with the spindle over bed Y 0. The bed moves along Y
/// under the spindle and the camera alike.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MachineCameraOutline {
    pub position: [f64; 3],
    pub target: [f64; 3],
    /// Its whole picture's vertical field of view, in degrees.
    pub fov: f64,
    /// Its whole picture's width over its height.
    pub aspect: f64,
}

/// A height map the project keeps for a device.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StoredHeightMap {
    pub device_id: String,
    pub map: HeightMap,
}

/// A position the project keeps by name (the domain's `SavedPosition`): machine coordinates,
/// mm.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedPositionOutline {
    pub id: SavedPositionId,
    pub name: String,
    pub machine: [f64; 3],
    /// The device (its machine id) it was taken on; None when not known.
    pub device: Option<String>,
    pub source: PositionSource,
}

/// The workspace as the presentation reads it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Outline {
    pub name: String,
    pub selected: Option<SetupId>,
    pub setups: Vec<SetupOutline>,
    /// The project's tool library, and its default tool's id.
    pub tools: Vec<Tool>,
    pub default_tool: Option<String>,
    /// The materials stock can be of (the domain's `STOCK_MATERIALS`).
    pub stock_materials: Arc<[String]>,
    pub rule_settings: RuleSettings,
    /// Every rule, which results name theirs by; the workspace settings list the configurable.
    pub rules: Vec<RuleOutline>,
    pub height_maps: Vec<StoredHeightMap>,
    /// The machines' machine definitions the project knows, the default first.
    pub definitions: Vec<MachineDefinitionOutline>,
    /// Probe anchor's setup, when the engine makes one.
    pub probe_anchor: Option<ProbeAnchorOutline>,
    /// The setup Add Setup adds: empty, without stock, on its machine definition's machine;
    /// None where the engine has none to offer.
    pub new_setup: Option<Setup>,
    /// The project's device (its profile's id), which new setups are set up for; None for the
    /// workspace profile.
    #[serde(default)]
    pub project_device: Option<String>,
    /// The positions the project keeps by name.
    #[serde(default)]
    pub saved_positions: Vec<SavedPositionOutline>,
}

/// Probe anchor: a setup "Probe anchor" on the project's machine with
/// one probing that finds an anchor, ready to add, or why there is none.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ProbeAnchorOutline {
    pub setup: Option<Setup>,
    /// Why it cannot be made, such as a tool library without a 3D probe.
    pub reason: Option<String>,
}

/// What an inspection probing measured, from the contacts it reported. Inspection sets no work
/// origin; nothing pauses for its result.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct InspectionReport {
    pub result: InspectionResult,
    /// The tolerance it is held to, mm; None shows no Pass or Fail.
    pub tolerance: Option<f64>,
    /// Whether it is within the tolerance: a line by its straightness, a rectangle by both sizes'
    /// deviation from nominal. None without a tolerance.
    pub pass: Option<bool>,
}

/// An inspection's measurements.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum InspectionResult {
    /// A straightness inspection: the line fitted to its points.
    Line {
        /// Its angle to the machine axis it runs nearest to, degrees, counter-clockwise positive.
        angle: f64,
        /// The spread of the points either side of the line, peak to valley, mm.
        straightness: f64,
        points: usize,
    },
    /// A rectangle: a boss or pocket measured on its four sides.
    Rectangle {
        /// Between its sides in X and in Y, mm.
        size: [f64; 2],
        /// Its nominal size, mm.
        nominal: [f64; 2],
        /// Midway between its sides, machine X and Y.
        centre: [f64; 2],
        /// Its corner angle's difference from 90°, degrees; None without 2 points on every side.
        squareness: Option<f64>,
    },
}

impl Outline {
    pub fn setup(&self, id: &SetupId) -> Option<&SetupOutline> {
        self.setups.iter().find(|plate| &plate.id == id)
    }

    pub fn selected_setup(&self) -> Option<&SetupOutline> {
        self.selected.as_ref().and_then(|id| self.setup(id))
    }
}

// ---------------------------------------------------------------------------------------------
// Ports

/// Why a project could not be read, written or outlined.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ProjectError {
    /// The document was made by another engine.
    #[error("the document is not one this workspace engine made")]
    ForeignDoc,
    #[error("could not read or write {path}: {message}")]
    Io { path: PathBuf, message: String },
    /// The file is not a project this engine reads.
    #[error("{path} is not a project file: {message}")]
    Format { path: PathBuf, message: String },
}

/// The workspace's rules: makes, edits and outlines documents. Every call is cheap and runs on
/// the UI thread.
pub trait WorkspaceEngine: Send + Sync {
    fn new_project(&self) -> WorkspaceDoc;
    /// A new document with the edit applied; `doc` stays as it was and shares what is unchanged.
    fn apply(&self, doc: &WorkspaceDoc, edit: &Edit) -> Result<WorkspaceDoc, Refusal>;
    fn outline(&self, doc: &WorkspaceDoc) -> Result<Arc<Outline>, ProjectError>;
    /// The document as device `device` has it, whose work offset is at machine X and Y
    /// `work_offset`: what the app shows and checks while connected, never what it saves.
    fn on_machine(&self, doc: &WorkspaceDoc, _device: &str, _work_offset: [f64; 2]) -> WorkspaceDoc {
        doc.clone()
    }
    /// Whether `b` leaves everything an undo restores as `a` has it (selection aside), so the
    /// edit between them is no undo step.
    fn same_for_undo(&self, a: &WorkspaceDoc, b: &WorkspaceDoc) -> bool;
    /// The machine X and Y a finished 3D probing of `setup` found its corner or centre at, from
    /// the contacts it reported (`measurement`), to keep as an anchor; None when it found none.
    fn probe_found(
        &self,
        _doc: &WorkspaceDoc,
        _plate: &SetupId,
        _measurement: &crate::machine::JobMeasurement,
    ) -> Option<[f64; 2]> {
        None
    }
    /// What an inspection probing of `setup` measured, from the contacts it reported
    /// (`measurement`); None when the setup has not one inspection, or the contacts fit nothing.
    fn inspection(
        &self,
        _doc: &WorkspaceDoc,
        _plate: &SetupId,
        _measurement: &crate::machine::JobMeasurement,
    ) -> Option<InspectionReport> {
        None
    }
    /// A device's anchors (machine X and Y) with `anchor` moved to `position`, as a probing found
    /// it, and the others as the machine keeps them (`follow`: whether they move with the
    /// first); None when this engine cannot say.
    fn moved_anchors(
        &self,
        _anchors: &[crate::machine::AnchorPosition],
        _anchor: &str,
        _position: [f64; 2],
        _follow: bool,
    ) -> Option<Vec<crate::machine::AnchorPosition>> {
        None
    }

    /// The review of a height map read after probing a grid of `expected` samples, when known;
    /// None when this engine cannot review maps.
    fn analyze_height_map(&self, _map: &HeightMap, _expected: Option<GridSize>) -> Option<HeightMapAnalysis> {
        None
    }

    /// What a probing strategy's picture shows (`StrategyScene`); None when this engine cannot
    /// say, or the strategy does not compile there. Compiles, so it runs off the UI thread.
    fn strategy_scene(&self, _doc: &WorkspaceDoc, _key: &StrategyPictureKey) -> Option<StrategyScene> {
        None
    }

    /// The interactive flow for `subject`; None when it has none (it cannot run on its own).
    fn interactive(&self, _doc: &WorkspaceDoc, _subject: &FlowSubject) -> Option<InteractiveSpec> {
        None
    }

    /// The program a flow runs: the operation alone, with `draft` applied and starting where the
    /// probe is, under its setup's assembly. Compiles, so it runs off the UI thread.
    fn interactive_program(
        &self,
        _doc: &WorkspaceDoc,
        _subject: &FlowSubject,
        _draft: &FlowDraft,
    ) -> Result<InteractiveProgram, Refusal> {
        Err(Refusal::new(INTERACTIVE_NOT_AVAILABLE))
    }

    /// The touches a flow's run sends one by one (`FlowRunMode::Touches`): its inspection with
    /// `draft` applied, from where the probe is, under its setup's assembly. Cheap: nothing compiles.
    fn interactive_touches(
        &self,
        _doc: &WorkspaceDoc,
        _subject: &FlowSubject,
        _draft: &FlowDraft,
    ) -> Result<Arc<InspectionRun>, Refusal> {
        Err(Refusal::new(INTERACTIVE_NOT_AVAILABLE))
    }

    /// What a flow's run sent touch by touch measured, from the slow contact of each of its side
    /// touches (`contacts`, machine coordinates, in order) and the probe's ball; None when they
    /// fit nothing, or this engine cannot say.
    fn interactive_report(
        &self,
        _doc: &WorkspaceDoc,
        _subject: &FlowSubject,
        _draft: &FlowDraft,
        _contacts: &[[f64; 3]],
    ) -> Option<InspectionReport> {
        None
    }

    /// The moves a flow's run makes, as the 3D view draws them in place of its setup's toolpath:
    /// `interactive_program`'s, started where the probe's tip is (`bed`, on the setup's bed, where
    /// the 3D view draws the tool), with the firmware's own moves. Only a picture. Compiles, so it
    /// runs off the UI thread.
    fn interactive_preview(
        &self,
        _doc: &WorkspaceDoc,
        _subject: &FlowSubject,
        _draft: &FlowDraft,
        _bed: [f64; 3],
    ) -> Result<Arc<ToolpathData>, Refusal> {
        Err(Refusal::new(INTERACTIVE_NOT_AVAILABLE))
    }
}

/// What a repository's project files are: the dialog filter's name and the extensions, without
/// dots.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileKind {
    pub name: &'static str,
    pub extensions: &'static [&'static str],
}

/// A project as a file holds it: its document, and what its 3D views show.
#[derive(Clone, Debug)]
pub struct OpenedProject {
    pub doc: WorkspaceDoc,
    pub view: ProjectView,
}

/// Project files. Reading and writing never block the caller.
pub trait ProjectRepository: Send + Sync {
    /// The files it opens and saves, for the file dialogs' filter.
    fn file_kind(&self) -> FileKind;
    fn open(&self, path: PathBuf) -> BoxFuture<'_, Result<OpenedProject, ProjectError>>;
    /// Writes the project as a whole: a failed save leaves the file as it was. What the saved
    /// file lacks (a model the Models library no longer has) comes back as notices.
    fn save(
        &self,
        doc: WorkspaceDoc,
        view: ProjectView,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<Vec<String>, ProjectError>>;
}
