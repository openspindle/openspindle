//! Commands: every change the shell, the viewers, the project, the machine and playback can be
//! asked for, as one typed value. Menus, shortcuts, buttons and a future control channel all
//! dispatch the same values.
//!
//! This file holds the enums; `families` holds the command families of the pages (Prepare, Job,
//! Device, Import, PCB, Help, Report), `catalog` the table every command id comes from, and
//! `shortcut` how shortcuts are shown.

use std::path::PathBuf;

use openspindle_mesh::Aabb;
use openspindle_ports::composition::{MaterialRef, NodePath};
use openspindle_ports::host::{AgentApp, DiagnosticsPatch};
use openspindle_ports::{
    Axis, ConnectRequest, DisconnectRequest, Edit, ItemRef, MachineCommand, OperationId, SetupId, ThemeMode,
    ViewVisibility, WriteAnchorsRequest, WriteConfigurationRequest,
};
use openspindle_scene::{Insets, OrbitCamera, PickId, Preset, Projection, Vec3, VisualStyle};
use serde::{Deserialize, Serialize};

use crate::history::StepId;
use crate::policy::ApprovalId;

mod catalog;
mod families;
mod shortcut;

pub(crate) use catalog::Route;
pub use catalog::{CommandSpec, Source, catalog, edit_spec, spec};
pub use families::{
    ArrangeTool, DeviceCmd, FlowCmd, HelpCmd, ImportCmd, JobCmd, MaterialCmd, ModelCmd, MoveAlong, PcbCmd,
    PickHover, PickMode, PrepareCmd, RelationSlot, ReportCmd, SelectMode, SetupEntity, ToolColumn, ToolScope,
    ToolTab, ToolsCmd, ToolsPendingChoice,
};
pub use shortcut::{Key, Modifiers, Shortcut};

// ---------------------------------------------------------------------------------------------
// Shell

/// The shell's pages: Home, the open documents, Job and Device.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Page {
    /// Where the app starts while no project is loaded: imports and recent projects.
    #[default]
    Home,
    /// An open document's view.
    Document(DocumentId),
    Job,
    Device,
}

impl Page {
    /// The viewer the page shows, if it has one.
    pub fn viewport(self) -> Option<ViewportId> {
        match self {
            Self::Document(id) => Some(ViewportId::Document(id)),
            Self::Job => Some(ViewportId::Job),
            Self::Home | Self::Device => None,
        }
    }
}

/// An open document, by the number it was opened as; never used again once it closes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct DocumentId(pub u32);

/// What a document shows.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DocumentSubject {
    /// The project the workspace holds.
    Project,
    /// A model of the Models library (a machine, a fixture, any model), by its id, in Design
    /// mode.
    Model(String),
}

/// A node of a model's document's tree, as its tree and its view select it: a model by its path
/// (the root for the model itself), a model's Origin, a named point by id among the points of
/// the model that holds it, or a face, an edge or a vertex of the exact geometry the model at
/// `node` draws, by index.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "camelCase")]
pub enum DesignItem {
    Model(NodePath),
    Origin(NodePath),
    Point { holder: NodePath, id: String },
    Face { node: NodePath, face: u32 },
    Edge { node: NodePath, edge: u32 },
    Vertex { node: NodePath, vertex: u32 },
}

/// What a document in Design mode selects and searches.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "camelCase", deny_unknown_fields)]
pub enum DesignCmd {
    /// Selects a node of its tree, or nothing; another node ends picking.
    Select(Option<DesignItem>),
    /// Its tree's search.
    Search(String),
    /// Starts picking where the point selected goes with a click in the view, or ends it.
    Pick(bool),
    /// Starts moving the part selected with drags in the view (its mount), or ends it.
    Move(bool),
}

/// How a document's view works on its subject.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Mode {
    /// The model itself: its origin, its children, its points and its source.
    Design,
    /// The setups, stock, part, operations, probing and tools: what was the Prepare page.
    Manufacture,
}

/// The resizable panels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PanelId {
    PrepareSidebar,
    JobDetails,
    JobProgram,
}

impl PanelId {
    pub const ALL: [PanelId; 3] = [PanelId::PrepareSidebar, PanelId::JobDetails, PanelId::JobProgram];

    /// The widths the panel accepts, points.
    pub fn range(self) -> std::ops::RangeInclusive<f32> {
        match self {
            Self::PrepareSidebar | Self::JobDetails => 320.0..=640.0,
            Self::JobProgram => 280.0..=640.0,
        }
    }
}

/// What waits on the user's answer about unsaved changes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "path", rename_all = "camelCase", deny_unknown_fields)]
pub enum Pending {
    /// A new project replaces this one.
    New,
    /// The project at the path (asked for when `None`) replaces this one.
    Open(Option<PathBuf>),
    /// The app quits.
    Close,
    /// The project's document closes, and a new project, not shown, replaces the project.
    CloseProject,
}

/// The modal dialog on show; one at a time.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "camelCase", deny_unknown_fields)]
pub enum Dialog {
    Settings,
    ToolLibrary,
    /// Finds and connects a device.
    Connect,
    /// The project has unsaved changes and `Pending` would drop them: save, discard or cancel.
    UnsavedChanges(Pending),
    /// Connecting elsewhere leaves a running job. The request is already marked confirmed: the
    /// dialog's confirm button dispatches it as it is.
    ConfirmConnect(ConnectRequest),
    /// Disconnecting leaves a running job (it keeps running). The request is already confirmed.
    ConfirmDisconnect(DisconnectRequest),
    /// The app is quitting while a job runs: the job keeps running without the app. Confirm
    /// with `ShellCmd::ConfirmQuit`, cancel with `CloseDialog`.
    ConfirmQuitWhileRunning,
    /// Restarting the controller: confirm with `MachineCmd::Reset { confirmed: true }`.
    ConfirmReset,
    /// Zero on these axes and clear the offset: confirm with the `Zero` command.
    ConfirmZero(Vec<Axis>),
    /// Sets the machine's work origin from the selected setup.
    SetWorkOffset,
    /// Measured heights: retrieve, the grid, clear.
    HeightMap,
    /// The machine's configuration file, to view and edit.
    DeviceConfiguration,
    /// Keeps where a probing of `setup` found its corner or centre (machine X and Y) as an anchor.
    SaveAsAnchor {
        setup: SetupId,
        position: [f64; 2],
    },
    /// Writes these anchors to the machine once confirmed: what changes, then Write anchors.
    WriteAnchors(WriteAnchorsRequest),
    /// The Material editor of a model: the Materials library's and the model's own, the one shown
    /// edited.
    Materials {
        model: String,
        material: Option<MaterialRef>,
    },
    /// The Models library: the machines, fixtures and other models, by category; for a setup, each
    /// fixture adds to it.
    Models(Option<SetupId>),
    /// Removing a model from the library, which cannot be undone: confirm with
    /// `ModelCmd::Remove(id)`.
    ConfirmRemoveModel {
        id: String,
        name: String,
    },
    /// Removing a material from the Materials library: confirm with
    /// `MaterialCmd::Remove(id)`; either answer goes back to the Material editor of
    /// `model`.
    ConfirmRemoveMaterial {
        model: String,
        id: String,
        name: String,
    },
    AddOperation(SetupId),
    /// The probing strategies, adding to the setup.
    Probing(SetupId),
    /// An operation's NC program.
    NcSource {
        setup: SetupId,
        operation: OperationId,
    },
    /// The import wizard: which setup, split by toolpath.
    Import,
    /// Connecting Autodesk Fusion: its add-in's install and pairing.
    Fusion,
    /// A Fusion setup sent with Send to OpenSpindle, by its send id: open or update its project?
    FusionSend(String),
    /// Gerber and drill files into a PCB operation, for the setup when given.
    Pcb(Option<SetupId>),
    /// A library tool for a PCB operation, then its cutting preset.
    PcbTool {
        setup: SetupId,
        operation: OperationId,
    },
    /// The project's design rule levels.
    WorkspaceSettings,
    /// The design rules' results.
    DesignRules,
    /// An error report, by its Error ID.
    ErrorReport(String),
    /// What the stored libraries could not read.
    LoadIssues,
    /// The G-code glossary.
    Glossary,
    /// The open-source licenses.
    Licenses,
    /// AI agents: the switch, the control channel, connected agents and installing in AI apps.
    Agents,
}

impl Dialog {
    /// Dialogs only the user opens: those the parity work added. Agents keep the ones they
    /// opened before (Settings, Tool library, Connect, the confirmations).
    pub fn is_user_only(&self) -> bool {
        !matches!(
            self,
            Self::Settings
                | Self::ToolLibrary
                | Self::Connect
                | Self::UnsavedChanges(_)
                | Self::ConfirmConnect(_)
                | Self::ConfirmDisconnect(_)
                | Self::ConfirmQuitWhileRunning
                | Self::ConfirmReset
        )
    }
}

/// The answer to [`Dialog::UnsavedChanges`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "path", rename_all = "camelCase", deny_unknown_fields)]
pub enum UnsavedChoice {
    /// Saves to `path`, or to the project's file when `None`, then goes on with what waited.
    Save(Option<PathBuf>),
    /// Drops the changes and goes on.
    Discard,
    /// Keeps the project as it is; what waited does not happen.
    Cancel,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "camelCase", deny_unknown_fields)]
pub enum ShellCmd {
    /// Shows the page; a document's only while it is open.
    SetPage(Page),
    /// Shows the subject's document, opening it first when it is not open.
    OpenDocument(DocumentSubject),
    /// Closes the document. The project's closes the project, asking first about unsaved
    /// changes ([`Pending::CloseProject`]).
    CloseDocument(DocumentId),
    /// Selects or searches in a document in Design mode.
    Design {
        document: DocumentId,
        cmd: DesignCmd,
    },
    OpenDialog(Dialog),
    CloseDialog,
    /// Chooses how the Project Settings dialog reports `rule`, until it is saved.
    RuleSeverity {
        rule: String,
        severity: openspindle_ports::RuleSeverity,
    },
    /// Drops the severities chosen in the Project Settings dialog.
    ResetRuleSeverities,
    /// A panel was resized (sent when the drag ends), points.
    SetPanelWidth {
        panel: PanelId,
        width: f32,
    },
    SetTheme(ThemeMode),
    /// The system's appearance is dark (or light): the shell reports it as it changes, for Color
    /// mode System. App only.
    SystemTheme(bool),
    DismissNotice(NoticeId),
    /// The user asked to quit: with unsaved changes it opens [`Dialog::UnsavedChanges`], else it
    /// approves the close (`ShellState::close_approved`).
    RequestClose,
    /// Answers [`Dialog::UnsavedChanges`].
    Unsaved(UnsavedChoice),
    /// Confirms [`Dialog::ConfirmQuitWhileRunning`]: quits, leaving the job running.
    ConfirmQuit,
    /// Approves a waiting request: it runs as the user's own command, once. User only.
    Approve(ApprovalId),
    /// Turns a waiting request down. User only.
    Deny(ApprovalId),
    /// The log level and automatic reports (Settings › Privacy). User only.
    SetDiagnostics(DiagnosticsPatch),
    /// Opens this app's macOS notification settings. User only.
    OpenNotificationSettings,
    /// AI agents may reach the app on its control channel. Off ends every agent request still
    /// waiting for approval; nothing running is touched. User only.
    SetAllowAgents(bool),
    /// Installs OpenSpindle in an AI app, as its Agents dialog row says. User only.
    InstallAgent(AgentApp),
    /// Installs OpenSpindle's add-in in Autodesk Fusion's add-ins folder, or updates it, as the
    /// Fusion dialog's row says. User only.
    InstallFusionAddIn,
}

// ---------------------------------------------------------------------------------------------
// View

/// The viewers, each with its own camera.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ViewportId {
    /// An open document's view.
    Document(DocumentId),
    Job,
}

/// A box to frame, millimetres, in scene coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FitBox {
    pub min: [f32; 3],
    pub max: [f32; 3],
}

impl FitBox {
    /// Whether it is a box: finite, with `min` at or below `max` on every axis.
    pub fn is_valid(&self) -> bool {
        (0..3).all(|i| self.min[i].is_finite() && self.max[i].is_finite() && self.min[i] <= self.max[i])
    }
}

impl From<Aabb> for FitBox {
    fn from(b: Aabb) -> Self {
        Self { min: b.min.to_array(), max: b.max.to_array() }
    }
}

impl From<FitBox> for Aabb {
    fn from(b: FitBox) -> Self {
        Aabb::new(Vec3::from_array(b.min), Vec3::from_array(b.max))
    }
}

/// What a click in a 3D view may select (Fusion's Selection Filters), each kind while it is on.
/// A model's view picks models and, of their geometry, faces, edges and vertices; the project's
/// view picks the models of its setups, their toolpaths and their diagnostics' flags. A kind that
/// is off passes a click to the next: a vertex to its edge, an edge to its face, a face to its
/// model, and a model to nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SelectionFilter {
    pub models: bool,
    pub faces: bool,
    pub edges: bool,
    pub vertices: bool,
    pub toolpaths: bool,
    pub diagnostics: bool,
}

impl Default for SelectionFilter {
    /// Everything selectable.
    fn default() -> Self {
        Self { models: true, faces: true, edges: true, vertices: true, toolpaths: true, diagnostics: true }
    }
}

/// What the pointer is over or what is highlighted: a scene pick, and the move when it is a
/// toolpath's. App never interprets it; present chose the ids.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PickHit {
    pub pick: PickId,
    /// The index into `Scene::toolpaths`, for a toolpath.
    pub toolpath: Option<usize>,
    pub move_index: Option<u32>,
    /// The face of a solid's model's geometry, where its mesh names one (`MeshData::faces`).
    pub face: Option<u32>,
    /// The edge of a solid's model's geometry near the pointer (`MeshData::edges`), and which of
    /// its ends (0 its first point, 1 its last) is too: where a vertex is.
    pub edge: Option<u32>,
    pub edge_end: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "camelCase", deny_unknown_fields)]
pub enum ViewCmd {
    /// The viewport's camera after a gesture.
    Camera {
        viewport: ViewportId,
        camera: OrbitCamera,
    },
    /// The viewport's size, points.
    Resized {
        viewport: ViewportId,
        size: [f32; 2],
    },
    /// Looks from a preset direction and asks the viewport to refit (sets `fit_pending`). One view change, no undo step.
    Preset {
        viewport: ViewportId,
        preset: Preset,
    },
    /// `Some`: frames the box (now, or on the first size when none is known yet) in what
    /// `covered`, the panels and cards over the view, leaves free. `None`: asks the viewport to
    /// send its scene's bounds (`ViewportState::fit_pending`).
    Fit {
        viewport: ViewportId,
        bounds: Option<FitBox>,
        #[serde(default)]
        covered: Insets,
    },
    /// Zooms about the centre: `step` steps in (positive) or out (negative).
    Zoom {
        viewport: ViewportId,
        step: i32,
    },
    ShowRapids(bool),
    /// Whether the views draw the reference grid: the Visibility panel's Grid row set to Show or
    /// Hide.
    ShowGrid(bool),
    /// What the views show of each kind of thing (the Visibility panel); kept in the preferences.
    Visibility(ViewVisibility),
    VisualStyle(VisualStyle),
    /// How the views project (View › Camera in Fusion); kept in the preferences.
    Projection(Projection),
    /// What a click in a model's view may select.
    SelectionFilter(SelectionFilter),
    /// What the pointer is over in a viewport (transient).
    Hover {
        viewport: ViewportId,
        target: Option<PickHit>,
    },
    /// What a listing or panel points at (transient).
    Highlight(Option<PickHit>),
    /// Shows or hides an item in the views. View state: no undo step; the project saves a node's.
    SetHidden {
        item: ItemRef,
        hidden: bool,
    },
}

// ---------------------------------------------------------------------------------------------
// Project, machine, playback

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "camelCase", deny_unknown_fields)]
pub enum ProjectCmd {
    New,
    /// Opens the project at the path; `None` asks for it with the file dialog.
    Open(Option<PathBuf>),
    /// Saves to the project's file; a project without one asks where, as `SaveAs(None)`.
    Save,
    /// Saves to the path; `None` asks for it with the file dialog.
    SaveAs(Option<PathBuf>),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "camelCase", deny_unknown_fields)]
pub enum MachineCmd {
    Discover,
    Connect(ConnectRequest),
    Disconnect(DisconnectRequest),
    Command(MachineCommand),
    /// A line typed in the console, sent to the machine as typed.
    ConsoleLine(String),
    /// Restarts the controller; the same device is connected again once it answers. Unconfirmed,
    /// it opens [`Dialog::ConfirmReset`], whose confirm sends it `confirmed`.
    Reset {
        confirmed: bool,
    },
    /// Runs the selected setup's ready program.
    Run,
    /// Stops whatever runs. Always dispatchable, never queued.
    Stop,
    /// Clears a finished job from the machine's snapshot.
    DismissJob,
    /// Reads the anchors the machine stores; during a job it waits until the job ends.
    ReadAnchors,
    /// Stores anchors on the machine (changes its settings).
    WriteAnchors(WriteAnchorsRequest),
    /// Reads the height map the machine probed last.
    ReadHeightMap,
    /// Reads the machine's switches, for diagnosis.
    ReadSwitches,
    /// Reads the machine's configuration file.
    ReadConfiguration,
    /// Saves a change to the machine's configuration file (changes its settings).
    WriteConfiguration(WriteConfigurationRequest),
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "camelCase", deny_unknown_fields)]
pub enum PlaybackCmd {
    Play,
    Pause,
    /// Plays when paused, pauses when playing.
    Toggle,
    /// Goes to a share of the program's time, 0–1.
    Seek(f32),
    /// Goes to the start of a move.
    SeekMove(u32),
    /// Shows a 1-based program line made: the moves before the first one after it are made,
    /// and the line stays the one on show until playback moves on (0 is the program's start).
    SeekLine(u32),
    /// How many times faster than the nominal pace it plays.
    Speed(f32),
}

// ---------------------------------------------------------------------------------------------
// Command

/// Everything the app can be asked to do.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "camelCase", deny_unknown_fields)]
pub enum Command {
    Shell(ShellCmd),
    View(ViewCmd),
    Project(ProjectCmd),
    /// The only commands that record undo steps.
    Edit(Edit),
    Undo,
    /// Undoes this step, only while it is the latest (a notice's Undo after a removal).
    UndoStep(StepId),
    Redo,
    Machine(MachineCmd),
    Playback(PlaybackCmd),
    Prepare(PrepareCmd),
    Job(JobCmd),
    Device(DeviceCmd),
    Import(ImportCmd),
    Model(ModelCmd),
    Material(MaterialCmd),
    Pcb(PcbCmd),
    Help(HelpCmd),
    Report(ReportCmd),
    Tools(ToolsCmd),
    Flow(FlowCmd),
}

// ---------------------------------------------------------------------------------------------
// Notices (their id is part of a command)

/// A notice's id, unique for the run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct NoticeId(pub u64);
