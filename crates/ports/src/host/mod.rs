//! The host services the app consumes: stored libraries, library models, Autodesk Fusion, KiCad, PCB
//! conversion, error reports, diagnostics settings, the last device, the built-in simulator,
//! importing programs and files, AI agents, and Home's pictures. Each trait is here; its data is
//! in the file of its name.
//!
//! Every call that can wait returns a `BoxFuture`, and none blocks its caller. Nothing here
//! moves the machine.

use std::path::PathBuf;
use std::sync::Arc;

use tokio::sync::watch;

use crate::BoxFuture;
use crate::machine::ConnectTarget;
use crate::project::{Finish, Frame3, Outline, SetupId, Tool, WorkspaceDoc};
use crate::toolpath::ToolpathData;

pub mod agents;
pub mod diagnostics;
pub mod files;
pub mod fusion;
pub mod import;
pub mod install;
pub mod kicad;
pub mod models;
pub mod notifications;
pub mod pcb;
pub mod pictures;
pub mod profiles;
pub mod reports;
pub mod simulator;
pub mod storage;

pub use agents::{AgentApp, AgentInstall, AgentsPort, AgentsStatus};
pub use diagnostics::{Diagnostics, DiagnosticsPatch, LogLevel};
pub use files::{FileFilter, LinkedRead, LinkedStatus};
pub use fusion::{
    FusionAddIn, FusionDocument, FusionFixtureSendRequest, FusionModel, FusionProgram, FusionProgramFile,
    FusionSendRequest, FusionSentSetup, FusionStatus, FusionTree, PairingRequest, SentMesh, attach_point_id,
};
pub use import::{
    ImportAnswer, ImportApplied, ImportFile, ImportOption, ImportPlan, ImportQuestion, ImportQuestionId,
    ImportStep, ImportTarget, ImportToken,
};
pub use install::InstallState;
pub use kicad::KicadPlot;
pub use models::{
    MeshSize, ModelAssetInfo, ModelFormat, ModelInfo, ModelSourceInfo, NewModel, STEP_EXTENSIONS,
};
pub use notifications::{
    NoNotifications, NotificationAnswer, NotificationSink, Notifications, SystemNotification,
};
pub use pcb::{PcbFailure, PcbFile, PcbProgram, PcbRequest, PcbResult, PcbState, PcbStatus};
pub use pictures::{Picture, PictureLookup, PictureSource};
pub use profiles::{
    MachineOutline, ProfileDevice, ProfileEdit, ProfileOutline, ProfilesEngine, ProfilesOutline, UserAnchor,
};
pub use reports::{ReportDetails, ReportSummary};
pub use simulator::{SimulatorPatch, SimulatorSettings, SimulatorStatus};
pub use storage::{
    LibraryEntry, LoadIssue, Loaded, MaterialLibrary, Profiles, StoredDoc, ToolCatalog, ToolCatalogs,
    ToolImport, ToolLibrary,
};

/// Why a host service could not do what it was asked.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum HostError {
    /// This build, or these services, do not have it.
    #[error("{0}")]
    NotAvailable(String),
    /// The request is not one the service takes, in words for the user.
    #[error("{0}")]
    Refused(String),
    #[error("could not read or write {path}: {message}")]
    Io { path: PathBuf, message: String },
    /// What was read is not what the service expects.
    #[error("{0}")]
    Format(String),
    /// The work was cancelled before it finished.
    #[error("cancelled")]
    Cancelled,
}

/// The app's stored libraries, each one versioned JSON document in the data folder: the tool
/// and material libraries, and the machine profiles.
pub trait StoragePort: Send + Sync {
    fn load_tools(&self) -> BoxFuture<'_, Result<Loaded<ToolLibrary>, HostError>>;
    fn save_tools(&self, library: ToolLibrary) -> BoxFuture<'_, Result<(), HostError>>;
    /// The Materials library; nothing stored is the starter library.
    fn load_materials(&self) -> BoxFuture<'_, Result<Loaded<MaterialLibrary>, HostError>>;
    fn save_materials(&self, library: MaterialLibrary) -> BoxFuture<'_, Result<(), HostError>>;
    fn load_profiles(&self) -> BoxFuture<'_, Result<Loaded<Profiles>, HostError>>;
    fn save_profiles(&self, profiles: Profiles) -> BoxFuture<'_, Result<(), HostError>>;
    /// What the loads so far could not read, for the load-issues dialog.
    fn load_issues(&self) -> Vec<LoadIssue>;
}

/// The packaged tool catalogs and tool library files.
pub trait ToolCatalogPort: Send + Sync {
    /// The packaged catalogs, and what could not be read (a failed catalog leaves the others).
    fn catalogs(&self) -> BoxFuture<'_, Result<ToolCatalogs, HostError>>;
    /// Stored and catalog tools together, stored winning, each with its catalog when unchanged.
    /// CPU work: callers run it off the UI thread.
    fn merge(&self, stored: &[Tool], catalogs: &[ToolCatalog]) -> Vec<LibraryEntry>;
    fn new_tool(&self, existing: &[Tool]) -> Tool;
    fn duplicate(&self, tool: &Tool, existing: &[Tool]) -> Tool;
    fn import(
        &self,
        bytes: Arc<[u8]>,
        file_name: String,
        library: Vec<Tool>,
    ) -> BoxFuture<'_, Result<ToolImport, HostError>>;
    fn export(&self, tools: Vec<Tool>) -> BoxFuture<'_, Result<Arc<[u8]>, HostError>>;
}

/// The models store: the library of models, and the meshes they are drawn with. The meshes are
/// read through the `ModelStore` (`ModelRef::Library`).
pub trait ModelsPort: Send + Sync {
    /// The meshes of the store.
    fn meshes(&self) -> BoxFuture<'_, Result<Vec<ModelAssetInfo>, HostError>>;
    /// Keeps a STEP file's mesh alone, checked first: the mesh a node draws it with, its exact
    /// geometry with it.
    fn add_mesh(
        &self,
        model: NewModel,
    ) -> BoxFuture<'_, Result<crate::project::composition::MeshSource, HostError>>;
    /// The library: the user's own models, then those that come with the app.
    fn list(&self) -> BoxFuture<'_, Result<Vec<ModelInfo>, HostError>>;
    /// Adds an uploaded GLB as a model of its mesh alone, tagged with nothing.
    fn upload(&self, model: NewModel) -> BoxFuture<'_, Result<ModelInfo, HostError>>;
    /// Tags a model with what it is for, or takes the tag off. A model tagged Fixture is a
    /// fixture.
    fn tag(
        &self,
        id: String,
        category: crate::project::composition::Category,
        on: bool,
    ) -> BoxFuture<'_, Result<ModelInfo, HostError>>;
    /// Keeps a model of the user's own in place of the library's of its id, or as a new one; a
    /// model that comes with the app is refused (a copy of it is the user's own).
    fn put(&self, model: crate::composition::Model) -> BoxFuture<'_, Result<ModelInfo, HostError>>;
    /// Removes a model, and the meshes only it draws.
    fn remove(&self, id: String) -> BoxFuture<'_, Result<(), HostError>>;
    /// Keeps a design sent from Autodesk Fusion as a fixture: each node's mesh in the store, and the
    /// model it is (`sent_model`) in place of the fixture of its name, which keeps its id, tags and
    /// defaults, or as a new one.
    fn keep_sent(&self, tree: FusionTree) -> BoxFuture<'_, Result<ModelInfo, HostError>>;
}

/// The link with Autodesk Fusion's add-in: pairing, its designs, and the setups it sends.
pub trait FusionPort: Send + Sync {
    /// The link's status, latest wins.
    fn status(&self) -> watch::Receiver<FusionStatus>;
    /// Pairs with the add-in's request `request_id`, with the six-digit `code` the user typed
    /// from Autodesk Fusion.
    fn pair(&self, request_id: String, code: String) -> BoxFuture<'_, Result<(), HostError>>;
    fn dismiss_pairing(&self, request_id: String);
    /// The designs in Fusion's active project, open in Fusion or not.
    fn documents(&self) -> BoxFuture<'_, Result<Vec<FusionDocument>, HostError>>;
    /// Asks the add-in to send every setup with toolpaths of the design `id` (a
    /// `FusionDocument::id`), as its Send to OpenSpindle does with none selected, opening it in
    /// Fusion first when it is not open: the send then comes as any other. Refused, saying why,
    /// for a design without a setup with toolpaths.
    fn send_document(&self, id: String) -> BoxFuture<'_, Result<(), HostError>>;
    /// Asks the add-in to send the setup `setup` (its id in the design) of the design `document`
    /// again, as its Send to OpenSpindle does: the send then comes as any other.
    fn send_setup(&self, document: String, setup: i64) -> BoxFuture<'_, Result<(), HostError>>;
    /// A design's picture (a `FusionDocument::id`) as PNG: for a design open in Fusion, drawn
    /// there at `size` pixels; else its stored thumbnail, at its own size. None when it has none,
    /// or the add-in or Fusion cannot send one (an older one). It never waits on an import, nor
    /// holds one up.
    fn thumbnail(&self, _id: String, _size: [u32; 2]) -> BoxFuture<'_, Result<Option<Arc<[u8]>>, HostError>> {
        Box::pin(async { Ok(None) })
    }
    fn disconnect(&self);
    /// A Fusion setup sent with Send to OpenSpindle, confirmed with the add-in (a paired
    /// `GET /v3/sends/{id}`): what a link or an offer names is never taken on trust.
    fn send_info(&self, id: String) -> BoxFuture<'_, Result<FusionSendRequest, HostError>>;
    /// Setup `setup` of the send (0 for a send of one) posted as one program of all its
    /// toolpaths, with the Makera Z1 post.
    fn send_program(&self, id: String, setup: usize) -> BoxFuture<'_, Result<FusionProgramFile, HostError>>;
    /// Setup `setup` of the send's part, meshed in its design's coordinates and mounted in its
    /// work coordinates; None when its setup has no model.
    fn send_part(&self, id: String, setup: usize) -> BoxFuture<'_, Result<Option<FusionModel>, HostError>>;
    /// Keeps `project` in the sent setup's Fusion document: its next sends open or update it.
    /// Only after the project is saved there.
    fn link_send(&self, id: String, project: PathBuf) -> BoxFuture<'_, Result<(), HostError>>;
    /// Done with a send, taken or declined: it leaves the status.
    fn dismiss_send(&self, id: String);
    /// The sidecar OpenSpindle's cascading Fusion post wrote for the NC file at `nc`, which the
    /// user dropped or chose: in the post's folder in Fusion's CAM folder, by the file's name or
    /// the program name it starts with, the one written after the file first. Only reads; None
    /// without one, and where Fusion is not.
    fn sidecar(&self, _nc: PathBuf) -> BoxFuture<'_, Option<Arc<str>>> {
        Box::pin(async { None })
    }
    /// The fixture sent with Send Fixture to OpenSpindle (`FusionStatus::fixture_send`) as a
    /// tree: its nodes, their meshes and named points, and its joints. An app without it refuses.
    fn send_tree(&self, _id: String) -> BoxFuture<'_, Result<FusionTree, HostError>> {
        Box::pin(async {
            Err(HostError::NotAvailable("Fixtures from Autodesk Fusion are not available here.".to_owned()))
        })
    }
}

/// OpenSpindle's add-in in Autodesk Fusion: whether Fusion's add-ins folder has the one that
/// comes with the app, and installing it there. Only Install writes, and only that folder.
pub trait FusionAddInPort: Send + Sync {
    /// The add-in as Fusion's add-ins folder has it now.
    fn look(&self) -> BoxFuture<'_, FusionAddIn>;
    /// Copies the app's add-in into Fusion's add-ins folder, in place of the one there. A copy
    /// that fails leaves the one there as it was. Never retried.
    fn install(&self) -> BoxFuture<'_, Result<(), HostError>>;
}

/// The pictures kept in the data folder (`pictures`), each for its source as it is now.
pub trait PictureCache: Send + Sync {
    fn lookup(&self, source: PictureSource) -> BoxFuture<'_, Result<PictureLookup, HostError>>;
    /// Keeps `picture` for `source`, in place of any kept for it before.
    fn keep(&self, source: PictureSource, picture: Picture) -> BoxFuture<'_, Result<(), HostError>>;
    /// Drops the pictures of project files that are gone, and of designs not seen for long.
    fn prune(&self) -> BoxFuture<'_, Result<(), HostError>>;
}

/// Draws pictures of projects and models as the 3D view shows them, off the window.
pub trait PictureRenderer: Send + Sync {
    /// The setup's stock, part (its model's GLB `part`, when it has one) and toolpath
    /// (`toolpath`, once computed) in `outline`, framed, in the light and dark themes, as
    /// `stamp`. Blocking: run it in `spawn_blocking`.
    fn setup(
        &self,
        outline: Arc<Outline>,
        plate: SetupId,
        part: Option<Arc<[u8]>>,
        toolpath: Option<Arc<ToolpathData>>,
        stamp: String,
    ) -> Result<Picture, HostError>;
    /// A model on its own in `finish`, with `own_colours` in its parts' own colours where they
    /// have them, framed, in the light and dark themes, as `stamp`: each of its parts' GLB where
    /// the part is in the model's frame (one at `Frame3::IDENTITY` for a model of one piece, a
    /// fixture's parts as they are put together). Blocking: run it in `spawn_blocking`.
    fn model(
        &self,
        parts: Vec<(Arc<[u8]>, Frame3)>,
        finish: Finish,
        own_colours: bool,
        stamp: String,
    ) -> Result<Picture, HostError>;
}

/// KiCad, as the KiCad the user installed plots a board, off the UI thread.
pub trait KicadPort: Send + Sync {
    /// Plots the KiCad board at `board` (a `.kicad_pcb`, or the board of a `.kicad_pro`) as it
    /// was last saved: its copper, solder mask and outline as Gerber files and its holes as an
    /// Excellon file, from its drill/place file origin. It only reads the board. Dropping the
    /// future stops it.
    fn plot(&self, board: PathBuf) -> BoxFuture<'_, Result<KicadPlot, HostError>>;
}

/// PCB conversion with pcb2gcode, off the UI thread.
pub trait PcbPort: Send + Sync {
    /// Converts Gerber and drill files into NC programs. Dropping the future cancels it.
    fn convert(&self, request: PcbRequest) -> BoxFuture<'_, Result<PcbResult, PcbFailure>>;
    /// The pcb2gcode the settings chose; None for the one on the path.
    fn executable(&self) -> Option<String>;
    fn set_executable(&self, executable: Option<String>) -> BoxFuture<'_, Result<PcbStatus, HostError>>;
    fn status(&self) -> BoxFuture<'_, PcbStatus>;
}

/// Error reports: what was reported or held back, sent only as the user allows.
pub trait ReportsPort: Send + Sync {
    /// The reports this run, newest last; rises in revision as they come.
    fn reports(&self) -> watch::Receiver<Arc<[ReportSummary]>>;
    fn details(&self, id: String) -> Option<ReportDetails>;
    /// Sends a report the user chose to send.
    fn send(&self, id: String) -> BoxFuture<'_, Result<(), HostError>>;
    /// The app's log, its last `max_bytes` at most, for Download log and Export Log….
    fn log_bytes(&self, max_bytes: Option<usize>) -> BoxFuture<'_, Result<Arc<[u8]>, HostError>>;
}

/// How much the log records, and whether errors are reported automatically.
pub trait DiagnosticsSettings: Send + Sync {
    fn get(&self) -> Diagnostics;
    /// Changes what the patch says, applied to the log at once, and stores it.
    fn update(&self, patch: DiagnosticsPatch) -> BoxFuture<'_, Result<Diagnostics, HostError>>;
    /// Whether errors can be reported at all (the build has somewhere to send them); without it,
    /// Settings › Privacy offers no automatic reports.
    fn reporting(&self) -> bool {
        false
    }
}

/// The device the app connected to last, for reconnecting at launch (which never moves the
/// machine).
pub trait LastDevicePort: Send + Sync {
    fn read(&self) -> BoxFuture<'_, Option<ConnectTarget>>;
    fn remember(&self, device: ConnectTarget) -> BoxFuture<'_, Result<(), HostError>>;
}

/// The built-in simulator, which the app runs as a child process while its setting is on.
/// It listens on the port its settings say (2223 unless changed); tests use a free port of
/// their own.
pub trait SimulatorControl: Send + Sync {
    fn settings(&self) -> SimulatorSettings;
    /// Whether it runs, latest wins.
    fn status(&self) -> watch::Receiver<SimulatorStatus>;
    /// Changes and stores its settings; turning it on starts it, off stops it.
    fn update(&self, patch: SimulatorPatch) -> BoxFuture<'_, Result<SimulatorSettings, HostError>>;
    fn start(&self) -> BoxFuture<'_, Result<(), HostError>>;
    fn stop(&self) -> BoxFuture<'_, Result<(), HostError>>;
    /// How many times faster than the machine it moves.
    fn set_speed(&self, speed: u8) -> BoxFuture<'_, Result<(), HostError>>;
}

/// Plans an import of NC and Fusion files into setups: which setup, split by toolpath.
pub trait ImportPlanner: Send + Sync {
    /// The plan for `files` against the project as it is, into `target`, with the questions it
    /// asks. A program's machine, its fixtures and its Autodesk Fusion machine are found by name
    /// among the project's models and `models` (the Models library's).
    fn plan(
        &self,
        doc: WorkspaceDoc,
        models: Vec<crate::composition::Model>,
        files: Vec<ImportFile>,
        target: ImportTarget,
    ) -> BoxFuture<'_, Result<ImportPlan, HostError>>;
    /// The packaged catalogs' tools, which a program's tools may fit where the project's library
    /// has none that does (as their product ID says); the app gives them once they are read.
    fn set_catalog(&self, _tools: Vec<crate::Tool>) {}
    /// What carrying out `plan` with the user's answers does to the project as it is now
    /// (`doc`): the edits, applied as one batch, and what to say.
    fn apply(
        &self,
        doc: &WorkspaceDoc,
        plan: &ImportPlan,
        answers: &[ImportAnswer],
    ) -> Result<ImportApplied, HostError>;
}

/// Reading and writing files the user chose (exports, imports, dropped files).
pub trait FilesPort: Send + Sync {
    fn read(&self, path: PathBuf) -> BoxFuture<'_, Result<Arc<[u8]>, HostError>>;
    /// Writes the file as a whole: a failed write leaves it as it was.
    fn write(&self, path: PathBuf, bytes: Arc<[u8]>) -> BoxFuture<'_, Result<(), HostError>>;
    /// The file an operation keeps a copy of, as it is now on disk. Only reads.
    fn linked_status(&self, path: PathBuf) -> BoxFuture<'_, LinkedStatus>;
    /// Reads a linked file again. Only reads.
    fn read_linked(&self, path: PathBuf) -> BoxFuture<'_, Result<LinkedRead, HostError>>;
}
