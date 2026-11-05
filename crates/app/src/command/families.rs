//! The command families of the Prepare, Job and Device pages, importing, PCB, help and error
//! reports.

use std::path::PathBuf;

use openspindle_ports::composition::Category;
use openspindle_ports::composition::{GeometryRef, Material, ModelEdit, NodeId, NodePath};
use openspindle_ports::host::{ImportAnswer, ProfileEdit, SimulatorPatch};
use openspindle_ports::{
    ChoiceTarget, FlowSubject, ItemRef, JobCameraPrefs, OperationId, ParamKey, ParamValue, SavedPositionId,
    SetupId, WorkLightPrefs,
};
use serde::{Deserialize, Serialize};

use super::{PickHit, ViewportId};

/// How a selection changes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SelectMode {
    /// Selects only these.
    #[default]
    Replace,
    /// Adds those not selected and drops those selected (⌘-click).
    Toggle,
    /// Adds them (Shift-click).
    Extend,
}

/// The tool arranging works with in the 3D view.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ArrangeTool {
    /// Selecting only.
    #[default]
    None,
    /// Dragging setup items (M).
    Move,
}

/// The axes a move follows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MoveAlong {
    #[default]
    Xy,
    X,
    Y,
    Z,
    Xyz,
}

/// What a click in the 3D view picks for an operation (`PrepareView::picking`): a path of its
/// toolpath to suppress or run again, the point its probing starts at (the parameter `key`
/// takes it), or an edge for its outline to trace or no longer (`key` holds the traced edges);
/// or, for an interactive flow on its operation, a point to move the tool to (`Flow`); or a point
/// an occurrence's relation names (`OccurrencePoint`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum PickMode {
    Paths {
        setup: SetupId,
        operation: OperationId,
    },
    Point {
        setup: SetupId,
        operation: OperationId,
        key: ParamKey,
    },
    Edges {
        setup: SetupId,
        operation: OperationId,
        key: ParamKey,
    },
    /// A point the flow's Position step moves the tool to once confirmed (`Flow::picked`); it
    /// changes nothing in the project. `operation` is the flow's (`FlowSubject::operation`): None
    /// for a strategy's run.
    Flow {
        setup: SetupId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        operation: Option<OperationId>,
    },
    /// What a probing operation probes (its `origin.reference`): a corner or edge of the stock or
    /// part, from its reference targets. Each pick is an edit of the operation.
    Datum {
        setup: SetupId,
        operation: OperationId,
    },
    /// A point of the setup's assembly the occurrence `id`'s relation or joint names, at `slot`: one
    /// of `NodeOutline::relation_points` (`PickAt`'s `index`). Each pick is an edit of the occurrence
    /// (`Edit::Occurrence`).
    UsePoint {
        setup: SetupId,
        id: NodeId,
        slot: RelationSlot,
    },
    /// A named point of a model an occurrence of the setup is of: where a click meets the setup's models
    /// is where it goes on the model (`ModelCmd::Edit`), which ends picking.
    ModelPoint {
        setup: SetupId,
        point: GeometryRef,
    },
}

/// Which point of an occurrence's relation or joint a pick names.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum RelationSlot {
    /// The point it is placed on.
    On,
    /// The other point of its mate at `index`.
    Mate { index: usize },
    /// The face its jointed node `node` touches.
    Touch { node: NodePath },
}

impl PickMode {
    pub fn setup(&self) -> &SetupId {
        match self {
            Self::Paths { setup: plate, .. }
            | Self::Point { setup: plate, .. }
            | Self::Edges { setup: plate, .. }
            | Self::Flow { setup: plate, .. }
            | Self::Datum { setup: plate, .. }
            | Self::UsePoint { setup: plate, .. }
            | Self::ModelPoint { setup: plate, .. } => plate,
        }
    }

    /// The operation it picks for; None for an occurrence's point or a model's.
    pub fn operation(&self) -> Option<&OperationId> {
        match self {
            Self::Paths { operation, .. }
            | Self::Point { operation, .. }
            | Self::Edges { operation, .. }
            | Self::Datum { operation, .. } => Some(operation),
            Self::Flow { operation, .. } => operation.as_ref(),
            Self::UsePoint { .. } | Self::ModelPoint { .. } => None,
        }
    }
}

/// What a click would pick now while picking: the point under the pointer, in the picking
/// setup's table coordinates (mm), and the edge or path there (`PrepareCmd::PickAt`'s `index`).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PickHover {
    pub point: [f64; 3],
    pub index: Option<u32>,
}

/// The Prepare page: what is selected, the tree's search, arranging and the design rules'
/// results. View state: no undo step, nothing sent to the machine.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "camelCase", deny_unknown_fields)]
pub enum PrepareCmd {
    Select {
        items: Vec<ItemRef>,
        mode: SelectMode,
    },
    ClearSelection,
    /// The tree's search text.
    Search(String),
    /// Shows or hides everything of a setup in the views.
    ShowAll {
        setup: SetupId,
        shown: bool,
    },
    Arrange(ArrangeTool),
    MoveAlong(MoveAlong),
    SnapToPoints(bool),
    /// Shows the design rules' results for the selected setup, or hides them.
    DesignRules(bool),
    /// Sets the setup up on the Models library's machine model `model` (`setup.machine`), as one
    /// undo step.
    UseMachine {
        setup: SetupId,
        model: String,
    },
    /// Adds an occurrence of a Models library model to the setup, on the table's Origin (`setup.use`), as
    /// one undo step.
    AddModel {
        setup: SetupId,
        model: String,
    },
    /// A setup's Read anchors fix: reads the connected device's anchors, keeps them in its
    /// profile and sets the project up for it while the setup is in it. Reads the machine only.
    ReadSetupAnchors(SetupId),
    /// Go to on a saved position: up to the clearance height and over its machine X and Y
    /// (`MoveTo`), on the device it was stored on only.
    GoToCoordinate(SavedPositionId),
    /// Starts picking in the 3D view for an operation, which ends Move, or ends it (None). View
    /// state.
    Pick(Option<PickMode>),
    /// A click while picking, on what was under the pointer: its pick, where (the picking setup's
    /// table coordinates, mm) and, for edges or paths, which (the edge's index in the setup's
    /// flattened `SetupOutline::edges`, or the path's in the operation's `OperationParts`). It
    /// makes the pick's change as one undo step.
    PickAt {
        viewport: ViewportId,
        target: Option<PickHit>,
        point: [f64; 3],
        index: Option<u32>,
    },
    /// What a click would pick now, while picking (transient).
    PickHover(Option<PickHover>),
    /// Selects a face, an edge or a vertex of a model of a setup in the 3D view, with its model
    /// in the tree, or no longer (None).
    SelectEntity(Option<SetupEntity>),
}

/// A face, an edge or a vertex of a model of a setup, as the 3D view selects it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetupEntity {
    pub setup: SetupId,
    pub entity: GeometryRef,
}

/// The Job page's own state: the run's options, its prompts, the timeline and the listing.
/// Nothing here is sent to the machine.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "camelCase", deny_unknown_fields)]
pub enum JobCmd {
    /// Run keeps the tool the machine holds (Keep T).
    KeepTool(bool),
    /// The line the next Run starts from; None for the program's first. User only.
    StartLine(Option<u64>),
    /// Clears the job that ended and chooses this line to start the next Run from. User only.
    ResumeFrom(u64),
    /// Hides the tool-change or pause prompt; the toolbar keeps its action.
    DismissPrompt,
    /// The timeline follows the machine again.
    BackToLive,
    /// The listing follows the line the machine plays.
    Follow(bool),
    /// Clears the console's view.
    ClearConsole,
    /// The anchor Save as anchor keeps the position as (`device:<id>`, `bed:<id>` or `new`).
    /// User only.
    SaveAnchorChoice(String),
    /// Whether the machine's other anchors move with its first when Save as anchor moves it.
    /// User only.
    SaveAnchorFollow(bool),
}

/// An interactive flow on the Prepare page (`PrepareView::flow`): starting one, its steps and
/// values, and the machine moves and run it ends in. User only, every one.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "camelCase", deny_unknown_fields)]
pub enum FlowCmd {
    /// Starts the subject's flow in place of any other, selecting its operation.
    Start(FlowSubject),
    /// The next step, once the step's rule allows it.
    Next,
    /// The step before; the values are kept.
    Back,
    /// Ends the flow at any step but while its run is going (Stop then).
    Cancel,
    /// One of the Choose step's choices.
    Choose(ChoiceTarget),
    /// A parameter row's value, kept in the flow (the operation keeps its own).
    Value { key: ParamKey, value: ParamValue },
    /// The name to store the run's result under; None stores nothing.
    StoreAs(Option<String>),
    /// Whether the run leaves the machine's work offset where its routine sets it (on by default);
    /// off puts the work offset from before the run back once it has run.
    SetWorkOffset(bool),
    /// Moves the tool to the picked point, in X and Y at a safe height, then down to `z_offset`
    /// above it when given.
    GoToPicked { z_offset: Option<f64> },
    /// Forgets the picked point without moving.
    DropPicked,
    /// Picks where the operation starts (`AppState::flow_start`), for Move XY and Move XYZ.
    PickStart,
    /// Runs the operation alone, compiled with the flow's values, from where the tool is.
    Run,
}

/// The Device page's own state and settings: the camera, the work light's timer, the built-in
/// simulator. Machine commands are `MachineCmd`s, never these.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "camelCase", deny_unknown_fields)]
pub enum DeviceCmd {
    /// Opens the connected machine's camera stream.
    CameraStart,
    CameraStop,
    CameraFullscreen(bool),
    /// The Job page's picture-in-picture (kept in the preferences).
    JobCamera(JobCameraPrefs),
    /// The work light's inactivity timer (kept in the preferences).
    WorkLight(WorkLightPrefs),
    /// The built-in simulator's settings. User only.
    Simulator(SimulatorPatch),
    /// How fast the built-in simulator moves. User only.
    SimulatorSpeed(u8),
    /// The jog card's step, mm: how far its buttons and keys jog.
    JogStep(f64),
    /// The jog card's speed, a share of the axes' maximum.
    JogSpeed(f64),
    /// The setup the Set Work Offset dialog sets the origin from.
    OriginAt([f64; 2]),
    /// Keyboard Jogging on or off: while on, the arrow keys and Page Up and Page Down jog as the
    /// pad's buttons do. Off at every start.
    JogKeys(bool),
    /// Hides the last command error.
    DismissError,
    /// Changes the machine profiles; kept on this computer, no undo step.
    Profiles(Box<ProfileEdit>),
    /// The project's machine: every setup on it, or on none, set up on the profile's machine model
    /// (`setups.machine`), as one undo step.
    UseProfile(String),
    /// Starts (true) or ends editing where the machine stores its anchors. User only.
    AnchorsEdit(bool),
    /// An anchor's machine X and Y while they are edited. User only.
    AnchorDraft {
        id: String,
        position: [f64; 2],
    },
    /// Probe anchor: adds the "Probe anchor" setup and opens the Job tab. User only.
    ProbeAnchor,
}

/// Importing programs, Autodesk Fusion, and exporting a setup's program.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "camelCase", deny_unknown_fields)]
pub enum ImportCmd {
    /// Import…: these files, or the ones a file dialog asks for when None.
    Files(Option<Vec<PathBuf>>),
    /// Files dropped on the 3D view: a project opens, anything else is imported.
    Drop(Vec<PathBuf>),
    /// Answers one of the import plan's questions.
    Answer(ImportAnswer),
    /// Carries out the plan, as one undo step.
    Apply,
    Cancel,
    /// Pairs with the add-in's request, with the six-digit code Autodesk Fusion shows. User only.
    FusionPair {
        request_id: String,
        code: String,
    },
    /// Cancels the pairing under way. User only.
    FusionDismissPairing,
    /// Lists the designs of the paired add-in's active project again.
    FusionRefresh,
    /// Imports the Fusion design, by its document id: the add-in sends every setup of it with
    /// toolpaths, as its Send to OpenSpindle does with none selected, opening it in Fusion first
    /// when it is not open; the send then comes as any other. User only.
    FusionImportDocument(String),
    /// Forgets the connection with Autodesk Fusion, here and in Fusion. User only.
    FusionDisconnect,
    /// Has Autodesk Fusion send the setup an operation came from again, which updates it.
    FusionUpdate {
        setup: SetupId,
        operation: OperationId,
    },
    /// A Fusion setup sent with Send to OpenSpindle, by its send id (the add-in's offer):
    /// confirmed with the add-in, then asked about. It opens, changes and posts nothing itself.
    /// User only.
    FusionSendOffered(String),
    /// Takes the send: opens or makes its project and imports the setup. User only.
    FusionSendConfirm(String),
    /// Declines the send. User only.
    FusionSendDismiss(String),
    /// Sets the setup's part from a STEP model: this file, or the one a file dialog asks for
    /// (`Edit::SetupPart`, one undo step).
    PartModel {
        setup: SetupId,
        path: Option<PathBuf>,
    },
}

/// The Materials library kept on this computer, which every model may be drawn in.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "camelCase", deny_unknown_fields)]
pub enum MaterialCmd {
    /// Keeps a material in the library, in place of its material of the same id or as a new one.
    Put(Box<Material>),
    /// Removes a material from the library, by id.
    Remove(String),
}

/// The Models library: adding, removing, tagging, copying and changing its models.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "camelCase", deny_unknown_fields)]
pub enum ModelCmd {
    /// Adds a STEP model to the library: this file, or the one a file dialog asks for.
    Add(Option<PathBuf>),
    /// Removes a model of the user's own from the library, by id.
    Remove(String),
    /// Tags a library model with what it is for, or takes the tag off: a model tagged Fixture is
    /// a fixture.
    Tag { id: String, category: Category, on: bool },
    /// Lists the Models library's models of a category in its dialog; None lists them all.
    Filter(Option<Category>),
    /// Makes the user's own copy of a model that comes with the app, under its name (the copy is
    /// then the one found by it), and opens it.
    Copy(String),
    /// Changes a model of the user's own, by id.
    Edit { model: String, edit: Box<ModelEdit> },
    /// Sets what the node `node` of model `model` draws from a STEP file: this file, or the one a
    /// file dialog asks for. The mesh goes into the models store, then the model draws it
    /// (`ModelEdit::Mesh`).
    Mesh { model: String, node: NodePath, path: Option<PathBuf> },
}

/// PCB: Gerber and drill files into a PCB operation, through pcb2gcode.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "camelCase", deny_unknown_fields)]
pub enum PcbCmd {
    /// These files, or the ones a file dialog asks for when None, for the setup when given. A
    /// KiCad board among them (`.kicad_pcb`, or a `.kicad_pro`) is plotted to its Gerber and
    /// drill files with KiCad.
    Files { setup: Option<SetupId>, paths: Option<Vec<PathBuf>> },
    /// Asks for a KiCad board with a file dialog, then takes it as `Files` does.
    Kicad { setup: Option<SetupId> },
    /// Converts the chosen files into the setup's PCB operation, off the UI thread.
    Convert,
    /// Stops a conversion under way.
    Cancel,
    /// The pcb2gcode to run; None for the one on the path. User only.
    SetExecutable(Option<String>),
    /// Checks pcb2gcode again (after installing or upgrading it).
    CheckAgain,
    /// Asks for the pcb2gcode to run with a file dialog, then sets it. User only.
    ChooseExecutable,
    /// Reads another Gerber or drill file into the operation, or the one a file dialog asks for
    /// when None.
    Replace { setup: SetupId, operation: OperationId, path: Option<PathBuf> },
    /// Reads the operation's linked file again.
    UpdateLinked { setup: SetupId, operation: OperationId },
    /// Opens the tool chooser for the operation (`Dialog::PcbTool`).
    ChooseTool { setup: SetupId, operation: OperationId },
}

/// The Help menu's own actions; its topics and dialogs are `ShellCmd`s.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "camelCase", deny_unknown_fields)]
pub enum HelpCmd {
    /// Saves the protocol trace to this file, or where a file dialog says.
    ExportProtocolTrace(Option<PathBuf>),
    /// Saves the app's log to this file, or where a file dialog says.
    ExportLog(Option<PathBuf>),
    /// Opens the releases page. User only.
    CheckForUpdates,
}

/// Error reports: data leaves the computer only through the user's Send.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "camelCase", deny_unknown_fields)]
pub enum ReportCmd {
    /// Sends the report with this Error ID. User only.
    Send(String),
    /// Opens a GitHub issue about the report. User only.
    OpenIssue(String),
}

/// The tool library's editor tabs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ToolTab {
    #[default]
    General,
    Geometry,
    Shaft,
    Presets,
    Holder,
    PostProcessor,
}

/// The tool library's columns, to sort by.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ToolColumn {
    #[default]
    Name,
    Diameter,
    Shank,
    Flutes,
}

/// Which tools the tool library lists: every catalog's and the user's, the user's own, or one
/// packaged catalog's.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", content = "id", rename_all = "camelCase", deny_unknown_fields)]
pub enum ToolScope {
    #[default]
    All,
    /// The tools chosen lately and those of this project.
    Recent,
    Mine,
    Catalog(String),
}

/// The answer to the tool library's unsaved-changes prompt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ToolsPendingChoice {
    /// Saves the edited tool, then does what waited.
    Save,
    /// Drops the edits, then does what waited.
    Discard,
    /// Keeps editing; what waited does not happen.
    Cancel,
}

/// The tool library: what it shows and the tool being edited. Library changes are
/// `Edit::LibraryTools` and `Edit::ToolAssign`; nothing here is sent to the machine.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "camelCase", deny_unknown_fields)]
pub enum ToolsCmd {
    /// Opens the tool library to choose the tool for one of a setup's tool numbers.
    Assign {
        setup: SetupId,
        number: Option<i64>,
    },
    /// Opens the tool library to choose the tool to load in the spindle (the Device Tool card).
    Load,
    /// Opens a tool in the editor, by id (unsaved edits are asked about first).
    Select(String),
    Tab(ToolTab),
    /// The list's search text: name, type, vendor, product ID or diameter.
    Search(String),
    /// The type the list shows (compared loosely); None for every type.
    Kind(Option<String>),
    /// The shank diameter the list shows, to the micrometre ("3.175"); None for every shank.
    Shank(Option<String>),
    Catalog(ToolScope),
    Sort {
        column: ToolColumn,
        descending: bool,
    },
    /// The editor's values (boxed: a tool is far larger than the other commands).
    Draft(Box<openspindle_ports::Tool>),
    New,
    /// Copies the edited tool into the user's tools (Copy to My tools for a catalog's).
    Duplicate,
    Delete,
    /// Undoes the latest deletion, while it is still the latest change.
    UndoDelete,
    /// Saves the edited tool to the library.
    Save,
    /// Chooses the edited tool: the default, and the setup's tool when assigning.
    Use,
    Close,
    Pending(ToolsPendingChoice),
    /// Adds the tools of a library file: this one, or the one a file dialog asks for.
    Import(Option<PathBuf>),
    /// Saves the user's tools as a library file: here, or where a file dialog says.
    Export(Option<PathBuf>),
    /// Reads the packaged catalogs again after a failure.
    RetryCatalogs,
}
