//! The application state `Core` owns: what present reads, nothing else writes. This file holds
//! the frame; each page's or feature's own state is in a file of its own.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use openspindle_mesh::MeshData;
use openspindle_ports::Reason;
use openspindle_ports::{
    ConsoleEntry, FileKind, ItemRef, JobPhase, MachineSnapshot, MachineState, ModelRef, NetworkDevice,
    Outline, PanelWidths, PlanKey, SetupId, ThemeMode, ToolpathData, ToolpathDiagnostic, ViewVisibility,
    WorkspaceDoc,
};
use openspindle_scene::{Insets, OrbitCamera, Projection, VisualStyle};

use crate::command::{
    Command, DesignItem, Dialog, DocumentId, DocumentSubject, FitBox, MachineCmd, Mode, NoticeId, Page,
    PanelId, PickHit, SelectionFilter, ViewportId,
};
use crate::history::{History, UndoLibraries, Undoable};
use crate::playback::PlanTiming;
use crate::policy::{ApprovalId, Origin, Outcome, TaskId};

mod accessories;
mod anchors;
mod camera;
mod configuration;
mod device;
mod diagnosis;
mod fusion;
mod height_map;
mod home;
mod import;
mod job;
mod libraries;
mod models;
mod pcb;
mod pictures;
mod prefs;
mod prepare;
mod reports;
mod setup;
mod simulator;
mod tools;
mod work;

pub use accessories::WorkLightIdle;
pub use anchors::AnchorsView;
pub use camera::CameraView;
pub use configuration::{ConfigurationOp, ConfigurationTarget, ConfigurationView};
pub use device::DeviceView;
pub use diagnosis::DiagnosisView;
pub use fusion::{FusionFixtureFlow, FusionSendFlow, FusionView, SendCase, SendPhase};
pub use height_map::HeightMapView;
pub use home::{DESIGN_PICTURE, HomePicture, HomePictures, model_picture_id, model_picture_parts};
pub use import::ImportView;
pub use job::{JobView, RunRecord, RunSession, StartLine};
pub use libraries::LibrariesView;
pub use models::ModelsView;
pub use pcb::{LinkedFile, PcbView};
pub use pictures::StrategyPictures;
pub use prefs::{NotificationPermission, PrefsView};
pub(crate) use prepare::{CompileKey, PreviewKey};
pub use prepare::{
    Flow, FlowOutcome, FlowPreview, FlowRun, FlowStart, PrepareView, Restoring, StepKind, Touching,
};
pub use reports::ReportsView;
pub use setup::{AnchorsRead, SetupView};
pub use simulator::SimulatorView;
pub use tools::{ToolStatus, ToolsView};
pub use work::{Underway, Work, WorkView};

/// How many console lines are kept.
pub const CONSOLE_CAPACITY: usize = 500;
/// How many notices are kept on show.
pub const NOTICE_CAPACITY: usize = 6;
/// How long a notice shows unless it says otherwise (sonner's default duration).
pub const NOTICE_LIFETIME: Duration = Duration::from_secs(4);
/// How many finished and running tasks are kept.
pub const TASK_CAPACITY: usize = 64;
/// How many requests may wait for approval at once (one per client).
pub const APPROVAL_CAPACITY: usize = 16;

/// A command another client asked for that waits for the user's approval.
#[derive(Clone, Debug, PartialEq)]
pub struct ApprovalRequest {
    pub id: ApprovalId,
    /// Who asked.
    pub origin: Origin,
    /// The exact command, with its values, that runs if the user approves it.
    pub command: Command,
    /// The command's label, for the request's title.
    pub label: &'static str,
    /// The machine (and for Run, the program) as it was when the request was made: it expires
    /// when this changes.
    pub context: ApprovalContext,
    /// When it was made: it expires [`APPROVAL_LIFETIME`] later.
    pub made_at: Instant,
}

impl ApprovalRequest {
    /// When it expires if nobody answers it.
    pub fn expires_at(&self) -> Instant {
        self.made_at + APPROVAL_LIFETIME
    }
}

/// How long a request waits for approval at most.
pub const APPROVAL_LIFETIME: Duration = Duration::from_secs(120);
/// How many answered requests are kept.
pub const ANSWERED_CAPACITY: usize = 64;

/// How a request for approval ended.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(tag = "kind", content = "value", rename_all = "camelCase")]
pub enum Answer {
    /// The user approved it, and this came of running it.
    Approved(Outcome),
    Denied,
    /// It no longer applied, for this reason.
    Expired(Reason),
}

/// What a request was made against: a new connection, another job or machine state voids it,
/// and for Run, another program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApprovalContext {
    pub connection: Option<String>,
    pub job: Option<(String, JobPhase)>,
    pub machine_state: Option<MachineState>,
    /// What the user is being asked to run, including options outside the plan.
    pub run: Option<RunApproval>,
}

impl ApprovalContext {
    /// The context of `command` in `state` now.
    pub fn of(state: &AppState, command: &Command) -> Self {
        let snapshot = &state.machine.snapshot;
        let run =
            matches!(command, Command::Machine(MachineCmd::Run)).then(|| ready_program(state)).flatten();
        Self {
            connection: snapshot.connection.id.clone(),
            job: snapshot.job.as_ref().map(|job| (job.id.clone(), job.phase)),
            machine_state: snapshot.telemetry.as_ref().map(|telemetry| telemetry.state),
            run,
        }
    }

    /// Whether the machine is as it was.
    pub fn machine_matches(&self, snapshot: &MachineSnapshot) -> bool {
        self.connection == snapshot.connection.id
            && self.job == snapshot.job.as_ref().map(|job| (job.id.clone(), job.phase))
            && self.machine_state == snapshot.telemetry.as_ref().map(|telemetry| telemetry.state)
    }
}

/// A Run approval covers both the requested setting and the tool actually eligible
/// to skip the change. The latter can change with telemetry, without a project edit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunApproval {
    pub setup: SetupId,
    pub key: PlanKey,
    pub start_line: Option<u64>,
    pub keep_tool: bool,
    pub kept_tool: Option<i32>,
}

pub fn ready_program(state: &AppState) -> Option<RunApproval> {
    let setup = state.workspace.outline.selected.clone()?;
    let key = state.toolpaths.get(&setup)?.ready()?.key;
    let keep_tool = state.job.keep_tool;
    Some(RunApproval {
        setup,
        key,
        start_line: crate::start_line(state),
        keep_tool,
        kept_tool: keep_tool.then(|| crate::keepable_tool(state)).flatten(),
    })
}

/// A background task a command started.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct TaskRecord {
    pub id: TaskId,
    /// The command's label.
    pub label: String,
    /// The command that started it; None for one the app started itself. While it runs, the
    /// command is pending (`availability`).
    #[serde(skip)]
    pub command: Option<Command>,
    pub origin: Origin,
    pub status: TaskStatus,
}

/// Where a task is.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(tag = "kind", content = "reason", rename_all = "camelCase")]
pub enum TaskStatus {
    Running,
    Succeeded,
    /// It ended with nothing done (a file dialog was cancelled, a stale result was dropped).
    Cancelled,
    Failed(Reason),
    /// The machine may have run it: nobody can tell. Check the machine before asking again.
    Unverified(Reason),
}

/// Everything the app knows, owned by `Core` on the UI thread.
#[derive(Debug)]
pub struct AppState {
    pub workspace: WorkspaceState,
    /// The setups with something to machine, by id.
    pub toolpaths: HashMap<SetupId, ToolpathSlot>,
    /// Every model the outline draws (beds, fixtures, parts), fetched and decoded once per model.
    pub models: HashMap<ModelRef, Slot<Arc<MeshData>>>,
    /// Every picture the outline names (machine definitions' product images, fixtures', probing strategies'),
    /// by asset key, fetched once and kept encoded: the UI decodes them.
    pub images: HashMap<String, Slot<Arc<[u8]>>>,
    pub machine: MachineStatus,
    pub job: JobView,
    pub shell: ShellState,
    pub view: ViewState,
    /// The stored preferences have been read (or failed to be): changes are saved from then on.
    pub prefs_loaded: bool,
    /// A file dialog covers the window's Stop (an rfd sheet on macOS without native menus):
    /// commands that open one are refused while a job is active. True unless the root says
    /// otherwise (`Core::set_dialogs_hide_stop`).
    pub dialogs_hide_stop: bool,
    /// The latest notices, oldest first.
    pub notices: VecDeque<Notice>,
    /// Rises with every change to the state (commands and background results).
    pub revision: u64,
    /// Requests from other clients waiting for the user's approval, oldest first: at most one
    /// per client.
    pub approvals: VecDeque<ApprovalRequest>,
    /// The latest background tasks commands started, oldest first, at most [`TASK_CAPACITY`].
    pub tasks: VecDeque<TaskRecord>,
    /// The background work under way, by what it is about.
    pub work: WorkView,
    /// How the latest requests for approval ended, oldest first, at most [`ANSWERED_CAPACITY`].
    pub answered: VecDeque<(ApprovalId, Answer)>,
    pub prepare: PrepareView,
    pub device: DeviceView,
    pub anchors: AnchorsView,
    pub height_map: HeightMapView,
    pub configuration: ConfigurationView,
    pub diagnosis: DiagnosisView,
    pub camera: CameraView,
    pub import: ImportView,
    pub fusion: FusionView,
    /// The control channel and the AI apps OpenSpindle is installed in, as the host reports them.
    pub agents: openspindle_ports::host::AgentsStatus,
    pub pcb: PcbView,
    pub reports: ReportsView,
    pub prefs: PrefsView,
    pub simulator: SimulatorView,
    /// The Models library, as the Models dialog shows it.
    pub model_library: ModelsView,
    pub libraries: LibrariesView,
    pub tools: ToolsView,
    pub setup: SetupView,
    /// The probing strategies' pictures' scenes, by key.
    pub pictures: StrategyPictures,
    /// Home's tiles' pictures.
    pub home: HomePictures,
}

impl AppState {
    /// Whether the project has changes that are not saved: only while its document is open. With
    /// none open the workspace is a new project nobody sees, which following the machine may
    /// change; nothing of it is the user's to lose.
    pub fn unsaved(&self) -> bool {
        self.workspace.dirty && self.shell.document_of(&DocumentSubject::Project).is_some()
    }

    /// The connected machine's machine definition: the one whose device models hold its model; None while none
    /// is connected, or for a machine no machine definition has.
    pub fn connected_definition(&self) -> Option<&openspindle_ports::MachineDefinitionOutline> {
        let model = &self.machine.snapshot.connection.device.as_ref()?.model;
        self.workspace.outline.definitions.iter().find(|kit| kit.device_models.contains(model))
    }

    /// The selected setup's toolpath slot.
    pub fn selected_toolpath(&self) -> Option<&ToolpathSlot> {
        self.workspace.outline.selected.as_ref().and_then(|id| self.toolpaths.get(id))
    }

    /// The picture's encoded bytes once they are fetched.
    pub fn image(&self, key: &str) -> Option<&Arc<[u8]>> {
        self.images.get(key).and_then(Slot::ready)
    }

    /// The model's mesh once it is decoded.
    pub fn mesh(&self, key: &ModelRef) -> Option<&Arc<MeshData>> {
        self.models.get(key).and_then(Slot::ready)
    }
}

/// The open project.
#[derive(Debug)]
pub struct WorkspaceState {
    pub doc: WorkspaceDoc,
    /// `doc` as the connected machine has it, its setups' work origins at the machine's work
    /// offset: what is shown and checked. Never saved, and `doc` itself without a machine.
    pub placed: WorkspaceDoc,
    /// The connected machine's id and its work offset's machine X and Y, which `placed` is at.
    pub work_offset: Option<(String, [f64; 2])>,
    /// The engine's outline of `placed`.
    pub outline: Arc<Outline>,
    pub history: History<Undoable>,
    /// The libraries as the latest edit, undo or redo left them.
    pub libraries: Arc<UndoLibraries>,
    /// The file it was opened from or saved to.
    pub file: Option<PathBuf>,
    /// It differs from what was opened or saved last in something an undo restores.
    pub dirty: bool,
    /// A file dialog is asking where to open or save.
    pub file_dialog: bool,
    /// What project files are, as the repository opens and saves them
    /// (`ProjectRepository::file_kind`).
    pub project_kind: FileKind,
    /// The document as opened or saved last.
    pub(crate) saved: WorkspaceDoc,
}

/// Something worked out in the background.
#[derive(Clone, Debug)]
pub enum Slot<T> {
    Pending,
    Ready(T),
    /// Why it could not be had, for the user.
    Failed(String),
}

impl<T> Slot<T> {
    pub fn ready(&self) -> Option<&T> {
        match self {
            Self::Ready(value) => Some(value),
            _ => None,
        }
    }

    pub fn is_pending(&self) -> bool {
        matches!(self, Self::Pending)
    }
}

/// A setup's toolpath: the plan key it is for, the plan once it is computed, and what its
/// references find apart from the plan.
#[derive(Clone, Debug)]
pub struct ToolpathSlot {
    pub key: PlanKey,
    /// Rises with every computation the app starts for the setup; a result of another is stale.
    pub generation: u64,
    pub slot: Slot<Arc<ToolpathData>>,
    /// The plan of the key before, while this one is computed: what the tree lists meanwhile.
    pub previous: Option<Arc<ToolpathData>>,
    /// When each move starts in the preview, with the plan.
    pub timing: Option<Arc<PlanTiming>>,
    /// The connected machine's configuration `timing` was made by (`Core::timing_source`); None
    /// for the setup's machine's defaults.
    pub timing_source: Option<String>,
    /// What the setup's references find that its plan key leaves out (the project's part and
    /// where the setup places it), as of the current document: the same `Arc` while unchanged.
    pub references: Arc<[ToolpathDiagnostic]>,
}

impl ToolpathSlot {
    pub fn ready(&self) -> Option<&Arc<ToolpathData>> {
        self.slot.ready()
    }

    /// The plan once it is computed, else the one before it while it is.
    pub fn latest(&self) -> Option<&Arc<ToolpathData>> {
        match &self.slot {
            Slot::Ready(data) => Some(data),
            Slot::Pending => self.previous.as_ref(),
            Slot::Failed(_) => None,
        }
    }

    /// The setup's diagnostics once its program is ready: the program's, then its references'.
    pub fn diagnostics(&self) -> impl Iterator<Item = &ToolpathDiagnostic> {
        let ready = self.ready();
        let references = ready.map_or(&[][..], |_| &self.references[..]);
        ready.into_iter().flat_map(|data| data.diagnostics.iter()).chain(references)
    }
}

/// The machine as the controller last published it, and its console.
#[derive(Debug)]
pub struct MachineStatus {
    /// Latest wins.
    pub snapshot: Arc<MachineSnapshot>,
    /// The latest console lines, oldest first, at most [`CONSOLE_CAPACITY`].
    pub console: VecDeque<ConsoleEntry>,
    /// Rises with every console line taken in, for memoising readers.
    pub console_revision: u64,
    /// The program rules a console line is held to before it is sent.
    pub console_rules: Arc<dyn openspindle_ports::ConsoleRules>,
    /// What the last search found.
    pub devices: Vec<NetworkDevice>,
    pub discovering: bool,
    /// The machine command, console line, reset or run sent and not yet answered, with its
    /// label. The next of those kinds waits for it (refused, never queued); Stop never does.
    pub in_flight: Option<(TaskId, &'static str)>,
}

/// An open document: its subject, in a mode.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Document {
    pub id: DocumentId,
    pub subject: DocumentSubject,
    pub mode: Mode,
    /// What its view selects and searches in Design mode.
    pub design: DesignView,
}

/// A document's view of its model in Design mode: what is selected in its tree and its 3D view,
/// its tree's search, whether a click in the view places the point selected, and whether drags
/// move the part selected.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DesignView {
    pub selection: Option<DesignItem>,
    pub search: String,
    /// A click in the view places the point selected (`DesignCmd::Pick`).
    pub picking: bool,
    /// Drags in the view move the part selected (`DesignCmd::Move`).
    pub moving: bool,
}

impl Default for DesignView {
    /// The model itself selected, nothing searched.
    fn default() -> Self {
        Self {
            selection: Some(DesignItem::Model(openspindle_ports::composition::NodePath::root())),
            search: String::new(),
            picking: false,
            moving: false,
        }
    }
}

/// The shell: page, open documents, dialog, panels, theme, quitting.
#[derive(Clone, Debug)]
pub struct ShellState {
    /// The page in front.
    pub page: Page,
    /// The open documents, in their tabs' order.
    pub documents: Vec<Document>,
    /// The number the next document opened gets.
    pub next_document: u32,
    pub dialog: Option<Dialog>,
    pub panel_widths: PanelWidths,
    pub theme: ThemeMode,
    /// The system's appearance is dark, as the shell last reported it (`ShellCmd::SystemTheme`).
    pub system_dark: bool,
    /// The user asked to quit and nothing holds it up: the root closes the window.
    pub close_approved: bool,
    /// Goes up each time something from outside asks for the user (a send from Autodesk Fusion):
    /// the window comes forward and the Dock icon bounces.
    pub attention: u64,
    /// The severities chosen in the Project Settings dialog and not yet saved, by rule.
    pub rule_severities: Vec<(String, openspindle_ports::RuleSeverity)>,
}

impl ShellState {
    /// The open document `id`.
    pub fn document(&self, id: DocumentId) -> Option<&Document> {
        self.documents.iter().find(|document| document.id == id)
    }

    /// The open document of `subject`.
    pub fn document_of(&self, subject: &DocumentSubject) -> Option<&Document> {
        self.documents.iter().find(|document| document.subject == *subject)
    }

    /// The document in front, if one is.
    pub fn front_document(&self) -> Option<&Document> {
        match self.page {
            Page::Document(id) => self.document(id),
            Page::Home | Page::Job | Page::Device => None,
        }
    }

    /// Whether the project's document is in front in Manufacture mode: what was the Prepare page.
    pub fn preparing(&self) -> bool {
        self.front_document().is_some_and(|document| {
            document.subject == DocumentSubject::Project && document.mode == Mode::Manufacture
        })
    }

    /// Whether the app shows in its dark appearance: Color mode, the system's for System.
    pub fn dark(&self) -> bool {
        match self.theme {
            ThemeMode::Light => false,
            ThemeMode::Dark => true,
            ThemeMode::System => self.system_dark,
        }
    }

    pub fn panel_width(&self, panel: PanelId) -> f32 {
        match panel {
            PanelId::PrepareSidebar => self.panel_widths.prepare_sidebar,
            PanelId::JobDetails => self.panel_widths.job_details,
            PanelId::JobProgram => self.panel_widths.job_program,
        }
    }
}

/// One viewer's camera and size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewportState {
    pub camera: OrbitCamera,
    /// Points; None until the viewer has been laid out.
    pub size: Option<[f32; 2]>,
    /// The viewer should send its scene's bounds to be framed (true at start).
    pub fit_pending: bool,
    /// Bounds to frame once a size is known, and what covers the view.
    pub pending_bounds: Option<(FitBox, Insets)>,
}

impl Default for ViewportState {
    fn default() -> Self {
        Self { camera: OrbitCamera::default(), size: None, fit_pending: true, pending_bounds: None }
    }
}

impl ViewportState {
    /// A viewer not laid out yet, its camera projecting as `projection`.
    pub fn projecting(projection: Projection) -> Self {
        let camera = OrbitCamera { projection, ..OrbitCamera::default() };
        Self { camera, ..Self::default() }
    }
}

/// How the viewers look.
#[derive(Clone, Debug)]
pub struct ViewState {
    pub viewports: HashMap<ViewportId, ViewportState>,
    pub show_rapids: bool,
    /// What the views show of each kind of thing, as the user chose it (else as the app does).
    pub visibility: ViewVisibility,
    pub style: VisualStyle,
    /// How the views project; every viewport's camera follows it.
    pub projection: Projection,
    /// What a click in a model's view may select.
    pub selection_filter: SelectionFilter,
    /// What the pointer is over, and in which viewer.
    pub hover: Option<(ViewportId, PickHit)>,
    pub highlight: Option<PickHit>,
    /// Items the views hide by their own eyes; the project saves the nodes among them.
    pub hidden: HashSet<ItemRef>,
}

impl ViewState {
    pub fn viewport(&self, id: ViewportId) -> ViewportState {
        self.viewports.get(&id).copied().unwrap_or_default()
    }

    pub fn camera(&self, id: ViewportId) -> OrbitCamera {
        self.viewport(id).camera
    }

    pub fn is_hidden(&self, item: &ItemRef) -> bool {
        self.hidden.contains(item)
    }
}

/// How much a notice matters.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NoticeLevel {
    /// Something done as asked.
    Success,
    Info,
    Warning,
    Error,
}

/// Something the user should see: a refusal, a failure, a result.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Notice {
    pub id: NoticeId,
    pub level: NoticeLevel,
    pub message: Reason,
    /// It goes by itself this long after it came; None stays until dismissed.
    #[serde(default)]
    pub expires_after: Option<Duration>,
    /// A second line under the message.
    #[serde(default)]
    pub description: Option<Reason>,
    /// What its button does ("Report…", "Reset now", "Undo"), dispatched as the user's own
    /// command, with the button's label.
    #[serde(default)]
    pub action: Option<Command>,
    #[serde(default)]
    pub action_label: Option<String>,
    /// Work under way: it shows a spinner until replaced.
    #[serde(default)]
    pub loading: bool,
}

impl Notice {
    /// A notice of `message` that goes after [`NOTICE_LIFETIME`], without a description, action
    /// or spinner.
    pub fn new(id: NoticeId, level: NoticeLevel, message: impl Into<Reason>) -> Self {
        Self {
            id,
            level,
            message: message.into(),
            expires_after: Some(NOTICE_LIFETIME),
            description: None,
            action: None,
            action_label: None,
            loading: false,
        }
    }
}
