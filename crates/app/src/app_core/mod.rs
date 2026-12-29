//! `Core`: applies commands to the state, starts background work and folds its results back in.
//!
//! This file holds the core, its dispatch (each command family to the file of its area), what
//! each pump follows and in which order, the background plumbing and the notices; each area's
//! `impl Core` is in a file of its own. An area that owns its fields (the camera's stream, the
//! console, the reports, the preferences, the Restore offer) follows the app through an [`Area`]
//! with the [`Cx`] the core lends it.

use std::collections::{HashMap, HashSet, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use openspindle_mesh::{MeshData, decode_glb};
use openspindle_ports::host::ReportSummary;
use openspindle_ports::{
    Availability, ConnectRequest, ConsoleDirection, ConsoleEntry, ConsoleTone, DisconnectRequest, Edit,
    HiddenItem, ItemRef, MachineError, MachineReason, MachineSnapshot, ModelRef, NetworkDevice,
    OpenedProject, OperationId, Outline, PlanKey, PrefsError, ProjectError, ProjectView, RunRequest,
    Services, SetupId, ToolpathData, ToolpathError, UiPrefs, ViewVisibility, Visibility, WorkLightPrefs,
    WorkspaceDoc,
};
use openspindle_ports::{ProgressReason, ProjectReason, Reason};
use openspindle_scene::{Vec2, Vec3};
use tokio::runtime::Handle;
use tokio::sync::{broadcast, watch};
use tokio::task::JoinHandle;

use crate::availability::{availability, file_dialog, playable};
use crate::command::{
    Command, DesignCmd, DeviceCmd, Dialog, DocumentId, DocumentSubject, FitBox, HelpCmd, ImportCmd, JobCmd,
    MachineCmd, MaterialCmd, Mode, Page, PanelId, PcbCmd, Pending, PlaybackCmd, PrepareCmd, ProjectCmd,
    ReportCmd, SelectMode, SelectionFilter, ShellCmd, UnsavedChoice, ViewCmd, ViewportId,
};
use crate::history::{History, StepId, UndoLibraries, Undoable};
use crate::playback::{JobPlayback, PlanTiming, machine_timing, nominal_timing};
use crate::policy::{ApprovalId, Effect, Origin, Outcome, TaskId, refused_to_others};
use crate::state::{
    ANSWERED_CAPACITY, APPROVAL_CAPACITY, APPROVAL_LIFETIME, Answer, AppState, ApprovalContext,
    ApprovalRequest, CONSOLE_CAPACITY, DesignView, Document, JobView, MachineStatus, NOTICE_CAPACITY, Notice,
    NoticeLevel, PrefsView, RunRecord, ShellState, Slot, TASK_CAPACITY, TaskRecord, TaskStatus, ToolpathSlot,
    ViewState, ViewportState, Work, WorkView, WorkspaceState, ready_program,
};
use crate::{Clock, NoticeId, Waker};

/// The core's [`Cx`], borrowed apart from the core; with an area's field, that area and its
/// context, so the area can follow the app with it.
macro_rules! cx {
    ($core:expr $(, $area:ident)?) => {{
        let Core { state, services, runtime, waker, clock, inbox, io_tasks, next_notice, $($area,)? .. } =
            &mut *$core;
        ($($area,)? Cx { state, services, runtime, waker, inbox, clock: &**clock, io_tasks, next_notice })
    }};
}

/// Lets the core's `area` follow the app: true when the state changed.
macro_rules! follow {
    ($core:expr, $area:ident) => {{
        let (area, mut cx) = cx!($core, $area);
        Area::follow(area, &mut cx)
    }};
}

mod accessories;
mod agents;
mod anchors;
mod approvals;
mod arrange;
mod camera;
pub(crate) mod checklist;
mod configuration;
mod coordinates;
mod diagnosis;
mod flow;
mod flow_touches;
pub(crate) mod fusion;
mod fusion_add_in;
mod fusion_send;
mod height_map;
mod home;
pub(crate) mod import;
mod machine;
mod materials;
mod models;
pub(crate) mod notifications;
mod origin;
mod pcb;
mod picking;
mod pictures;
mod playback;
mod prefs;
mod profiles;
mod reports;
pub(crate) mod run;
mod run_session;
mod selection;
mod session;
mod setup;
mod shell;
mod simulator;
mod toolpaths;
mod tools;
mod workspace;

pub(crate) use coordinates::go_to_coordinate_availability;
pub(crate) use flow::flow_availability;
pub use flow::flow_start_ready;
use machine::machine_status;
pub(crate) use picking::picking_availability;
use prefs::{PrefField, PrefsTouched, current_prefs, projection_from, style_from};
use session::ProjectDone;
pub(crate) use session::ProjectSession;

/// How many results may wait for the UI thread.
const INBOX_CAPACITY: usize = 256;
/// How long preferences wait after a change before they are written.
const PREFS_DEBOUNCE: Duration = Duration::from_millis(500);
/// How much one zoom step zooms.
const ZOOM_STEP: f32 = 1.25;

/// A background result for the UI thread.
enum Event {
    /// How the user answered a system notification (a send from Autodesk Fusion).
    Notification {
        id: String,
        answer: openspindle_ports::host::NotificationAnswer,
    },
    Toolpath {
        setup: SetupId,
        key: PlanKey,
        generation: u64,
        /// The configuration its timing was made by (`Core::timing_source`).
        source: Option<String>,
        result: Result<(Arc<ToolpathData>, Arc<PlanTiming>), ToolpathError>,
    },
    /// A ready plan timed again by another configuration; None when it could not be.
    Retimed {
        setup: SetupId,
        key: PlanKey,
        source: Option<String>,
        timing: Option<Arc<PlanTiming>>,
    },
    Model {
        key: ModelRef,
        result: Result<Arc<MeshData>, String>,
    },
    Image {
        key: String,
        result: Result<Arc<[u8]>, String>,
    },
    Opened {
        task: TaskId,
        request: u64,
        path: PathBuf,
        result: Result<OpenedProject, ProjectError>,
    },
    Saved {
        task: TaskId,
        /// The project session the save was started in.
        session: ProjectSession,
        doc: WorkspaceDoc,
        path: PathBuf,
        then: Option<Pending>,
        result: Result<Vec<String>, ProjectError>,
    },
    /// A file dialog closed: the path chosen, or None when it was cancelled.
    FileChosen {
        task: TaskId,
        purpose: FilePurpose,
        path: Option<PathBuf>,
    },
    PrefsLoaded(Result<UiPrefs, PrefsError>),
    PrefsSaved(Result<(), PrefsError>),
    Discovered {
        task: TaskId,
        result: Result<Vec<NetworkDevice>, MachineError>,
    },
    Machine {
        task: TaskId,
        op: MachineOp,
        result: Result<(), MachineError>,
    },
    /// A machine request's task panicked before it posted its result.
    MachineStopped {
        task: TaskId,
    },
    /// Application-wide work a background task finished (libraries, catalogs, preferences,
    /// the machine), applied on the UI thread by the area that started it. Work for the project
    /// posts a [`ProjectDone`] through [`session::ProjectPost`] instead.
    Done(Box<dyn FnOnce(&mut Core) + Send>),
    /// Project work finished, for the project session it was started in (session.rs).
    Project {
        session: ProjectSession,
        done: ProjectDone,
    },
}

/// The command being executed: who asked, and what came of it so far.
struct Exec {
    /// The command being executed: what the work it starts was asked by.
    command: Command,
    origin: Origin,
    refused: Option<Reason>,
    task: Option<TaskId>,
    step: Option<StepId>,
}

/// What a file dialog asks a path for.
enum FilePurpose {
    /// A project to open (unsaved changes were dealt with before asking).
    Open,
    /// Where to save, then what waited on the save.
    SaveAs { then: Option<Pending> },
    /// Where to write an export (Help › Export Protocol Trace…, Export Log…).
    Export(reports::Export),
}

/// A machine request in flight, for its result.
enum MachineOp {
    Connect(ConnectRequest),
    Disconnect,
    Command(&'static str),
    ConsoleLine,
    Reset,
    /// Setting a simulator's bed before a Run (which then did not run).
    SimulateBed,
    /// A Run that a Stop or Disconnect overtook while its bed was set: not sent.
    RunStopped,
    Run,
    Stop,
}

impl MachineOp {
    fn label(&self) -> &'static str {
        match self {
            Self::Connect(_) => "Connect",
            Self::Disconnect => "Disconnect",
            Self::Command(label) => label,
            Self::ConsoleLine => "Console",
            Self::Reset => "Reset",
            Self::SimulateBed | Self::RunStopped => "Run",
            Self::Run => "Run",
            Self::Stop => "Stop",
        }
    }
}

/// Where background tasks post their results: a bounded channel, then a wake of the UI.
#[derive(Clone)]
struct Inbox {
    tx: SyncSender<Event>,
    waker: Waker,
}

impl Inbox {
    /// Posts from a task; waits (without blocking a worker) while the inbox is full.
    async fn post(&self, mut event: Event) {
        loop {
            match self.tx.try_send(event) {
                Ok(()) => {
                    (self.waker)();
                    return;
                }
                Err(TrySendError::Full(back)) => {
                    event = back;
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
                Err(TrySendError::Disconnected(_)) => return,
            }
        }
    }
}

/// What an area follows the app with: the state, the core's services, runtime, waker, inbox and
/// clock, the saves in flight and the next notice's number.
struct Cx<'a> {
    state: &'a mut AppState,
    services: &'a Services,
    runtime: &'a Handle,
    waker: &'a Waker,
    inbox: &'a Inbox,
    clock: &'a dyn Clock,
    io_tasks: &'a mut Vec<JoinHandle<()>>,
    next_notice: &'a mut u64,
}

/// A part of the core that owns its fields and follows the app each pump (`Core::pump`).
trait Area {
    /// Takes in what came for it and acts on the state: true when the state changed.
    fn follow(&mut self, cx: &mut Cx) -> bool;
}

/// What follows a new machine snapshot, in this order.
const ON_SNAPSHOT: [fn(&mut Core); 11] = [
    Core::snapshot_changed,
    Core::follow_work_offset,
    |core| _ = follow!(core, machine_notifications),
    Core::configuration_snapshot,
    Core::diagnose,
    Core::follow_anchors,
    Core::follow_tool_setter,
    Core::setup_anchors_read,
    Core::profiles_follow_connection,
    Core::remember_device,
    |core| _ = follow!(core, restore),
];

/// What follows the app each pump, in this order, after the events, the machine's snapshot and
/// the plans' timing: each says whether it changed the state (the ones that only start work, no).
const EACH_PUMP: [fn(&mut Core) -> bool; 15] = [
    Core::refresh_checks,
    Core::flow_follow,
    |core| quietly(core, Core::pcb_follow),
    |core| quietly(core, Core::strategy_pictures),
    |core| quietly(core, Core::document_models),
    |core| quietly(core, Core::home_pictures),
    |core| quietly(core, Core::model_pictures),
    |core| quietly(core, Core::fusion_send_tick),
    Core::expire_waiting,
    |core| follow!(core, console),
    |core| follow!(core, camera),
    |core| follow!(core, reports),
    Core::advance_playback,
    |core| core.work_light_tick(core.clock.now()),
    |core| follow!(core, prefs),
];

/// Runs a follower that only starts work: it does not change the state the pump reports.
fn quietly(core: &mut Core, follow: fn(&mut Core)) -> bool {
    follow(core);
    false
}

/// The machine's console lines as they come (`ConsoleFeed::follow`).
struct ConsoleFeed {
    lines: broadcast::Receiver<ConsoleEntry>,
}

impl Area for ConsoleFeed {
    /// Takes the console lines that came in; a gap becomes a note.
    fn follow(&mut self, cx: &mut Cx) -> bool {
        let mut changed = false;
        loop {
            let entry = match self.lines.try_recv() {
                Ok(entry) => entry,
                Err(broadcast::error::TryRecvError::Lagged(missed)) => {
                    let sequence = cx.state.machine.console.back().map_or(0, |e| e.sequence.wrapping_add(1));
                    ConsoleEntry {
                        sequence,
                        at: unix_ms() as f64,
                        direction: ConsoleDirection::Note,
                        text: format!("… dropped {missed} lines"),
                        tone: ConsoleTone::Quiet,
                    }
                }
                Err(_) => break,
            };
            let console = &mut cx.state.machine.console;
            console.push_back(entry);
            while console.len() > CONSOLE_CAPACITY {
                console.pop_front();
            }
            cx.state.machine.console_revision += 1;
            changed = true;
        }
        changed
    }
}

/// The app's core: owns the state, applies commands and folds background results back in. Lives
/// on the UI thread; nothing it calls there blocks except [`Core::shutdown`].
pub struct Core {
    state: AppState,
    services: Services,
    runtime: Handle,
    waker: Waker,
    clock: Arc<dyn Clock>,
    inbox: Inbox,
    events: Receiver<Event>,
    snapshots: watch::Receiver<Arc<MachineSnapshot>>,
    console: ConsoleFeed,
    /// Job and machine alerts, followed once per snapshot (notifications.rs).
    machine_notifications: notifications::MachineNotifications,
    /// The error reports this run, as the reports port lists them (reports.rs).
    reports: reports::ReportFeed,
    /// The tasks that wake the UI on machine snapshots and console lines.
    forwarders: Vec<JoinHandle<()>>,
    /// Saves and preference writes in flight, which shutdown waits for.
    io_tasks: Vec<JoinHandle<()>>,
    /// The setups' toolpath computations (toolpaths.rs).
    compute: Compute,
    open_request: u64,
    next_notice: u64,
    /// The preferences as stored, and when they are written next (prefs.rs).
    prefs: Prefs,
    /// The command `execute` is applying.
    exec: Option<Exec>,
    /// The machine's tasks: their ids, and what stops and interrupts them (machine.rs).
    tasks: MachineTasks,
    /// The interactive run's Restore offer (flow/run.rs).
    restore: flow::Restore,
    next_approval: u64,
    /// The camera's stream (camera.rs).
    camera: camera::CameraFeed,
    /// The project's session: New and Open start another (session.rs).
    session: ProjectSession,
}

/// The setups' toolpath computations (toolpaths.rs).
#[derive(Default)]
struct Compute {
    /// Setups with a computation running (at most one each), with its key and generation.
    computing: HashMap<SetupId, (PlanKey, u64)>,
    /// Setups whose plan is being timed again, with its key and the configuration it is timed by.
    retiming: HashMap<SetupId, (PlanKey, Option<String>)>,
    generation: u64,
}

/// The preferences as stored, and when they are written next (prefs.rs).
struct Prefs {
    saved: UiPrefs,
    due: Option<Instant>,
    /// Preferences the user changed before the stored ones were read.
    touched: PrefsTouched,
}

/// The machine's tasks: their ids, and what stops and interrupts them (machine.rs).
struct MachineTasks {
    next: u64,
    /// Rises with every Stop and Disconnect the user sends: a request cancelled after one was
    /// cancelled by the user.
    interrupts: u64,
    /// The interrupt count when each running machine task started.
    started: HashMap<TaskId, u64>,
    /// Rises with every Stop, Disconnect, Connect and Reset, from any origin, before it is sent.
    /// A Run task holds the lock while it compares and hands its program to the port, so no
    /// Stop can slip between the two. Never held across an await.
    stops: Arc<Mutex<u64>>,
}

impl std::fmt::Debug for Core {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Core").field("state", &self.state).finish_non_exhaustive()
    }
}

impl Drop for Core {
    fn drop(&mut self) {
        for task in &self.forwarders {
            task.abort();
        }
    }
}

impl Core {
    /// A core on a new project. It starts reading the preferences, forwarding the machine's
    /// snapshots and console, and computing the new project's toolpaths and models.
    pub fn new(services: Services, runtime: Handle, waker: Waker, clock: Arc<dyn Clock>) -> Self {
        let (tx, events) = std::sync::mpsc::sync_channel(INBOX_CAPACITY);
        let inbox = Inbox { tx, waker: waker.clone() };
        // The answers to the system's notifications come back to the UI thread as events.
        let answers = inbox.clone();
        services.notifications.listen(Box::new(move |id, answer| {
            if answers.tx.try_send(Event::Notification { id, answer }).is_ok() {
                (answers.waker)();
            }
        }));
        let engine = services.workspace.clone();
        let doc = engine.new_project();
        let mut notices = VecDeque::new();
        let outline = engine.outline(&doc).unwrap_or_else(|error| {
            log::error!("the new project has no outline: {error}");
            notices.push_back(Notice::new(
                NoticeId(0),
                NoticeLevel::Error,
                ProjectReason::NewUnread { error: error.to_string() },
            ));
            Arc::new(empty_outline())
        });
        let same = engine.clone();
        let history = History::new(move |a: &Undoable, b: &Undoable| {
            same.same_for_undo(&a.doc, &b.doc) && Arc::ptr_eq(&a.libraries, &b.libraries)
        });
        let snapshots = services.machine.snapshots();
        let console = ConsoleFeed { lines: services.machine.console() };
        let reports = reports::ReportFeed::new(&services);
        let camera = camera::CameraFeed::new(&services, &runtime, &waker);
        let prefs = UiPrefs::default();
        let state = AppState {
            workspace: WorkspaceState {
                saved: doc.clone(),
                placed: doc.clone(),
                work_offset: None,
                doc,
                outline,
                history,
                libraries: Arc::default(),
                file: None,
                dirty: false,
                file_dialog: false,
                project_kind: services.projects.file_kind(),
            },
            toolpaths: HashMap::new(),
            models: HashMap::new(),
            images: HashMap::new(),
            machine: MachineStatus {
                snapshot: snapshots.borrow().clone(),
                console: VecDeque::new(),
                console_revision: 0,
                console_rules: services.console_rules.clone(),
                devices: Vec::new(),
                discovering: false,
                in_flight: None,
            },
            job: JobView::default(),
            shell: ShellState {
                // A new project, nothing loaded yet: Home, no document open.
                page: Page::Home,
                documents: Vec::new(),
                next_document: 0,
                dialog: None,
                panel_widths: prefs.panel_widths,
                theme: prefs.theme,
                system_dark: false,
                close_approved: false,
                attention: 0,
                rule_severities: Vec::new(),
            },
            view: ViewState {
                viewports: HashMap::from([(
                    ViewportId::Job,
                    ViewportState::projecting(projection_from(prefs.projection)),
                )]),
                show_rapids: prefs.show_rapids,
                visibility: ViewVisibility::default(),
                style: style_from(prefs.visual_style),
                projection: projection_from(prefs.projection),
                selection_filter: SelectionFilter::default(),
                hover: None,
                highlight: None,
                hidden: HashSet::new(),
            },
            prefs_loaded: false,
            dialogs_hide_stop: true,
            notices,
            revision: 0,
            approvals: VecDeque::new(),
            tasks: VecDeque::new(),
            work: WorkView::default(),
            answered: VecDeque::new(),
            prepare: Default::default(),
            device: Default::default(),
            anchors: Default::default(),
            height_map: Default::default(),
            configuration: Default::default(),
            diagnosis: Default::default(),
            camera: Default::default(),
            import: Default::default(),
            fusion: Default::default(),
            agents: Default::default(),
            pcb: Default::default(),
            reports: Default::default(),
            prefs: PrefsView { prefs: prefs.clone(), ..Default::default() },
            simulator: Default::default(),
            model_library: Default::default(),
            libraries: Default::default(),
            tools: Default::default(),
            setup: Default::default(),
            pictures: Default::default(),
            home: Default::default(),
        };
        let machine_notifications = notifications::MachineNotifications::new(&state.machine.snapshot);
        let mut core = Self {
            state,
            services,
            runtime,
            waker,
            clock,
            inbox,
            events,
            snapshots,
            console,
            machine_notifications,
            reports,
            forwarders: Vec::new(),
            io_tasks: Vec::new(),
            compute: Compute::default(),
            open_request: 0,
            next_notice: 1,
            prefs: Prefs { saved: prefs, due: None, touched: PrefsTouched::default() },
            exec: None,
            tasks: MachineTasks {
                next: 1,
                interrupts: 0,
                started: HashMap::new(),
                stops: Arc::new(Mutex::new(0)),
            },
            restore: flow::Restore::default(),
            next_approval: 1,
            camera,
            session: ProjectSession::first(),
        };
        core.start_forwarders();
        core.start_simulator();
        core.start_fusion();
        core.start_agents();
        core.load_prefs();
        core.reconnect_last_device();
        core.load_tools();
        core.load_profiles();
        // The models Home lists, which imports and setups find fixtures among.
        core.list_models();
        core.load_materials();
        core.refresh();
        core
    }

    pub fn state(&self) -> &AppState {
        &self.state
    }

    /// Whether a file dialog covers the window's Stop. True (the safe default) refuses the
    /// commands that open one while a job is active. The root sets false on Windows and Linux,
    /// where rfd's dialogs leave the window usable, and on macOS only once native menus with a
    /// working Stop item have installed.
    pub fn set_dialogs_hide_stop(&mut self, hides: bool) {
        if self.state.dialogs_hide_stop != hides {
            self.state.dialogs_hide_stop = hides;
            self.bump();
        }
    }

    /// Whether the project differs from what was opened or saved last.
    pub fn has_unsaved_changes(&self) -> bool {
        self.state.unsaved()
    }

    /// Applies a command from the user. Never fails: a refusal becomes a notice.
    pub fn dispatch(&mut self, cmd: Command) {
        let _ = self.execute(cmd, Origin::User);
    }

    /// Applies a command from `origin`, and says what came of it.
    ///
    /// Stop is sent first, for every origin, before any policy or approval step: only the
    /// machine's own answer can refuse it. Commands other clients may not send are refused;
    /// their machine commands wait for the user's approval. A refusal shows as a notice only for
    /// the user's own commands.
    pub fn execute(&mut self, cmd: Command, origin: Origin) -> Outcome {
        log::trace!("execute {} from {origin:?}", cmd.id());
        if matches!(cmd, Command::Machine(MachineCmd::Stop)) {
            let task = self.send_stop(origin);
            return Outcome::Started { task, revision: self.bump() };
        }
        if !origin.is_user() {
            if let Some(reason) = refused_to_others(&self.state, &cmd) {
                return Outcome::Refused { reason: reason.into() };
            }
            if let Effect::Machine(_) = cmd.effect() {
                return self.request_approval(cmd, origin);
            }
        }
        if let Command::Shell(ShellCmd::Approve(id)) = cmd {
            return self.answer(id, true);
        }
        if let Command::Shell(ShellCmd::Deny(id)) = cmd {
            return self.answer(id, false);
        }
        let available = availability(&self.state, &cmd);
        if !available.allowed {
            let reason = available.reason.unwrap_or_else(|| MachineReason::NotAvailable.into());
            if origin.is_user() {
                self.notice(NoticeLevel::Warning, reason.clone());
                self.bump();
            }
            return Outcome::Refused { reason };
        }
        self.exec = Some(Exec { command: cmd.clone(), origin, refused: None, task: None, step: None });
        self.apply_command(cmd);
        let exec = self.exec.take();
        let revision = self.bump();
        match exec {
            Some(Exec { refused: Some(reason), .. }) => Outcome::Refused { reason },
            Some(Exec { task: Some(task), .. }) => Outcome::Started { task, revision },
            Some(Exec { step, .. }) => Outcome::Applied { step, revision },
            None => Outcome::Applied { step: None, revision },
        }
    }

    fn apply_command(&mut self, cmd: Command) {
        match cmd {
            Command::Shell(cmd) => self.shell(cmd),
            Command::View(cmd) => self.view(cmd),
            Command::Project(cmd) => self.project(cmd),
            Command::Edit(edit) => self.edit(edit),
            Command::Undo => self.undo(),
            Command::UndoStep(step) => self.undo_step(step),
            Command::Redo => self.redo(),
            Command::Machine(cmd) => self.machine(cmd),
            Command::Playback(cmd) => self.playback(cmd),
            Command::Prepare(cmd) => self.prepare(cmd),
            Command::Job(cmd) => match cmd {
                JobCmd::KeepTool(keep) => self.keep_tool(keep),
                JobCmd::StartLine(line) => self.choose_start_line(line),
                JobCmd::ResumeFrom(line) => self.resume_from(line),
                JobCmd::DismissPrompt => self.dismiss_prompt(),
                JobCmd::BackToLive => self.back_to_live(),
                JobCmd::Follow(follow) => self.follow(follow),
                JobCmd::ClearConsole => self.clear_console(),
                JobCmd::SaveAnchorChoice(_) | JobCmd::SaveAnchorFollow(_) => self.save_anchor(cmd),
            },
            Command::Device(cmd) => match cmd {
                DeviceCmd::CameraStart
                | DeviceCmd::CameraStop
                | DeviceCmd::CameraFullscreen(_)
                | DeviceCmd::JobCamera(_) => self.camera(cmd),
                DeviceCmd::WorkLight(prefs) => self.work_light(prefs),
                DeviceCmd::Simulator(_) | DeviceCmd::SimulatorSpeed(_) => self.simulator(cmd),
                DeviceCmd::JogStep(step) => self.state.device.jog_step = Some(step),
                DeviceCmd::JogSpeed(speed) => self.state.device.jog_speed = Some(speed),
                DeviceCmd::JogKeys(on) => self.state.device.jog_keys = on,
                DeviceCmd::OriginAt(at) => self.state.device.origin_at = Some(at),
                DeviceCmd::AnchorsEdit(_) | DeviceCmd::AnchorDraft { .. } | DeviceCmd::ProbeAnchor => {
                    self.anchors_device(cmd)
                }
                DeviceCmd::DismissError => {
                    self.state.device.error_dismissed = self.state.machine.snapshot.connection.error.clone();
                    self.state.device.command_error = None;
                }
                DeviceCmd::Profiles(_) | DeviceCmd::UseProfile(_) => self.device_profiles(cmd),
            },
            Command::Import(cmd) => self.import(cmd),
            Command::Model(cmd) => self.model(cmd),
            Command::Material(MaterialCmd::Put(material)) => self.put_material(*material),
            Command::Material(MaterialCmd::Remove(id)) => self.remove_material(&id),
            Command::Pcb(cmd) => self.pcb(cmd),
            Command::Help(cmd) => self.help(cmd),
            Command::Report(cmd) => self.report(cmd),
            Command::Tools(cmd) => self.tools(cmd),
            Command::Flow(cmd) => self.flow(cmd),
        }
    }

    /// Bumps the state's revision: the new one.
    fn bump(&mut self) -> u64 {
        self.state.revision += 1;
        self.state.revision
    }

    pub fn dispatch_all(&mut self, cmds: impl IntoIterator<Item = Command>) {
        for cmd in cmds {
            self.dispatch(cmd);
        }
    }

    /// Whether `cmd` can be dispatched now, and why not (see [`crate::availability`]).
    pub fn availability(&self, cmd: &Command) -> Availability {
        availability(&self.state, cmd)
    }

    /// Takes in background results and machine updates, and moves playback on. True when the
    /// state changed.
    pub fn pump(&mut self) -> bool {
        let mut changed = false;
        while let Ok(event) = self.events.try_recv() {
            self.apply(event);
            changed = true;
        }
        if self.snapshots.has_changed().unwrap_or(false) {
            self.state.machine.snapshot = self.snapshots.borrow_and_update().clone();
            for follow in ON_SNAPSHOT {
                follow(self);
            }
            changed = true;
        }
        // A configuration read, a connection or a plan that became ready times plans again.
        if changed {
            self.retime_toolpaths();
        }
        for follow in EACH_PUMP {
            changed |= follow(self);
        }
        self.io_tasks.retain(|task| !task.is_finished());
        if changed {
            self.bump();
        }
        changed
    }

    /// Whether the UI should draw the next frame without waiting for an event (playback plays).
    pub fn wants_animation(&self) -> bool {
        self.state.job.playback.playing
    }

    /// Before the app quits: writes changed preferences, waits for saves and preference writes in
    /// flight, then disconnects the machine without stopping a job. Waits at most `within`. Runs
    /// on the UI thread, which it blocks.
    pub fn shutdown(&mut self, within: Duration) {
        if self.state.prefs_loaded && current_prefs(&self.state) != self.prefs.saved {
            self.save_prefs();
        }
        let tasks = std::mem::take(&mut self.io_tasks);
        let machine = self.services.machine.clone();
        let connected = self.state.machine.snapshot.is_connected();
        let (done_tx, done_rx) = std::sync::mpsc::sync_channel::<()>(1);
        self.runtime.spawn(async move {
            let drain = async {
                for task in tasks {
                    if let Err(error) = task.await {
                        log::warn!("a save did not finish: {error}");
                    }
                }
                if connected {
                    // Disconnecting never stops the program: a running job keeps running.
                    if let Err(error) = machine.disconnect(DisconnectRequest { confirmed: Some(true) }).await
                    {
                        log::warn!("disconnecting on quit failed: {error}");
                    }
                }
            };
            if tokio::time::timeout(within, drain).await.is_err() {
                log::warn!("shutdown did not finish within {within:?}");
            }
            let _ = done_tx.try_send(());
        });
        if done_rx.recv_timeout(within + Duration::from_millis(100)).is_err() {
            log::warn!("shutdown timed out");
        }
        for task in self.forwarders.drain(..) {
            task.abort();
        }
    }

    // -----------------------------------------------------------------------------------------
    // Background plumbing

    fn spawn<F>(&self, future: F) -> JoinHandle<()>
    where
        F: std::future::Future<Output = ()> + Send + 'static,
    {
        self.runtime.spawn(future)
    }

    /// Spawns a machine request's future, which posts `task`'s result. If it panics instead,
    /// the task still ends (Failed), so the in-flight gate always clears.
    fn spawn_machine<F>(&self, task: TaskId, future: F)
    where
        F: std::future::Future<Output = ()> + Send + 'static,
    {
        let inbox = self.inbox.clone();
        self.spawn(async move {
            if let Err(error) = tokio::spawn(future).await {
                log::error!("machine task {task:?} stopped: {error}");
                inbox.post(Event::MachineStopped { task }).await;
            }
        });
    }

    fn start_forwarders(&mut self) {
        let mut snapshots = self.services.machine.snapshots();
        let waker = self.waker.clone();
        self.forwarders.push(self.spawn(async move {
            while snapshots.changed().await.is_ok() {
                waker();
            }
        }));
        let mut console = self.services.machine.console();
        let waker = self.waker.clone();
        self.forwarders.push(self.spawn(async move {
            while let Ok(()) | Err(broadcast::error::RecvError::Lagged(_)) = console.recv().await.map(|_| ())
            {
                waker();
            }
        }));
        let mut reports = self.services.reports.reports();
        let waker = self.waker.clone();
        self.forwarders.push(self.spawn(async move {
            while reports.changed().await.is_ok() {
                waker();
            }
        }));
    }

    fn apply(&mut self, event: Event) {
        match event {
            Event::Notification { id, answer } => self.notification_answered(id, answer),
            Event::Toolpath { setup: plate, key, generation, source, result } => {
                self.toolpath_done(plate, key, generation, source, result)
            }
            Event::Retimed { setup: plate, key, source, timing } => self.retimed(plate, key, source, timing),
            Event::Model { key, result } => {
                let slot = match result {
                    Ok(mesh) => Slot::Ready(mesh),
                    Err(message) => {
                        self.notice(
                            NoticeLevel::Warning,
                            ProjectReason::ModelNotShown {
                                key: key.to_string(),
                                message: message.to_string(),
                            },
                        );
                        Slot::Failed(message)
                    }
                };
                self.state.models.insert(key, slot);
            }
            Event::Image { key, result } => {
                let slot = match result {
                    Ok(bytes) => Slot::Ready(bytes),
                    // A picture that cannot be read shows its fallback icon: the log says why.
                    Err(message) => {
                        log::warn!("picture {key} could not be read: {message}");
                        Slot::Failed(message)
                    }
                };
                self.state.images.insert(key, slot);
            }
            Event::Opened { task, request, path, result } => {
                if request != self.open_request {
                    self.finish_task(task, TaskStatus::Cancelled);
                    return;
                }
                self.end_work(&Work::OpenProject);
                match result {
                    Ok(opened) => {
                        self.replace_doc(opened.doc, opened.view, Some(path.clone()));
                        self.models_follow_library();
                        self.remember_project(&path);
                        self.open_project();
                        self.finish_task(task, TaskStatus::Succeeded);
                    }
                    Err(error) => {
                        self.notice(
                            NoticeLevel::Error,
                            ProjectReason::OpenFailed { error: error.to_string() },
                        );
                        self.finish_task(task, TaskStatus::Failed(error.to_string().into()));
                    }
                }
            }
            Event::Saved { task, session, doc, path, then, result } => {
                self.end_work(&Work::SaveProject);
                let status = match &result {
                    Ok(_) => TaskStatus::Succeeded,
                    Err(error) => TaskStatus::Failed(error.to_string().into()),
                };
                self.finish_task(task, status);
                match result {
                    // Saved for a project since replaced: the file is written, but it is not
                    // the current project's, and what waited on the save does not go on.
                    Ok(lacks) if session != self.session => {
                        let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
                        self.remember_project(&path);
                        self.notice(NoticeLevel::Info, ProjectReason::Saved { name });
                        for lack in lacks {
                            self.notice(NoticeLevel::Warning, lack);
                        }
                    }
                    Ok(lacks) => {
                        let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
                        self.remember_project(&path);
                        self.state.workspace.file = Some(path);
                        self.state.workspace.saved = doc;
                        self.update_dirty();
                        self.notice(NoticeLevel::Info, ProjectReason::Saved { name });
                        for lack in lacks {
                            self.notice(NoticeLevel::Warning, lack);
                        }
                        if let Some(pending) = then {
                            self.go_on(pending);
                        }
                    }
                    Err(error) => self
                        .notice(NoticeLevel::Error, ProjectReason::SaveFailed { error: error.to_string() }),
                }
            }
            Event::FileChosen { task, purpose, path } => {
                self.state.workspace.file_dialog = false;
                // Cancelled: nothing happens, and what waited does not either.
                let Some(path) = path else {
                    self.finish_task(task, TaskStatus::Cancelled);
                    return;
                };
                match purpose {
                    FilePurpose::Open => self.start_open(path, Some(task)),
                    FilePurpose::SaveAs { then } => self.start_save(path, then, Some(task)),
                    FilePurpose::Export(export) => self.export_to(export, path, task),
                }
            }
            Event::PrefsLoaded(result) => {
                self.state.prefs_loaded = true;
                match result {
                    Ok(stored) => {
                        // What the user changed before the load stays; the rest is as stored.
                        let touched = std::mem::take(&mut self.prefs.touched);
                        let merged = touched.merge(stored.clone(), current_prefs(&self.state));
                        self.state.shell.theme = merged.theme;
                        self.state.shell.panel_widths = merged.panel_widths;
                        self.state.view.show_rapids = merged.show_rapids;
                        self.state.view.style = style_from(merged.visual_style);
                        shell::set_projection(&mut self.state.view, projection_from(merged.projection));
                        self.state.prefs.prefs = merged.clone();
                        self.prefs.saved = stored.clone();
                        if merged != stored {
                            self.schedule_prefs_save();
                        }
                    }
                    Err(error) => {
                        self.prefs.touched = PrefsTouched::default();
                        self.prefs.saved = current_prefs(&self.state);
                        self.notice(
                            NoticeLevel::Warning,
                            ProjectReason::PreferencesUnread { error: error.to_string() },
                        );
                    }
                }
            }
            Event::PrefsSaved(result) => {
                if let Err(error) = result {
                    self.notice(
                        NoticeLevel::Warning,
                        ProjectReason::PreferencesUnsaved { error: error.to_string() },
                    );
                }
            }
            Event::Discovered { task, result } => {
                self.state.machine.discovering = false;
                match result {
                    Ok(devices) => {
                        self.state.machine.devices = devices;
                        self.finish_task(task, TaskStatus::Succeeded);
                    }
                    Err(error) => {
                        self.notice(
                            NoticeLevel::Error,
                            MachineReason::FindingFailed { error: error.to_string() },
                        );
                        self.finish_task(task, TaskStatus::Failed(error.to_string().into()));
                    }
                }
            }
            Event::Done(done) => done(self),
            Event::Project { session, done } => match session == self.session {
                true => self.project_done(done),
                false => self.project_dropped(done),
            },
            Event::MachineStopped { task } => {
                if self.state.machine.in_flight.is_some_and(|(running, _)| running == task) {
                    self.state.machine.in_flight = None;
                }
                let label = self.state.tasks.iter().find(|t| t.id == task).map(|t| t.label.clone());
                if label.as_deref() == Some("Find machines") {
                    self.state.machine.discovering = false;
                }
                // The request reached the controller before its future ran: its outcome is unknown.
                let reason = MachineReason::RequestStopped;
                self.tasks.started.remove(&task);
                self.finish_task(task, TaskStatus::Unverified(reason.clone().into()));
                let name = label.as_deref().unwrap_or("Machine").to_owned();
                self.notice(NoticeLevel::Warning, Reason::About { name, reason: Box::new(reason.into()) });
            }
            Event::Machine { task, op, result } => {
                if self.state.machine.in_flight.is_some_and(|(running, _)| running == task) {
                    self.state.machine.in_flight = None;
                }
                let started = self.tasks.started.remove(&task);
                let by_user = started.is_some_and(|count| count != self.tasks.interrupts);
                let status = match &result {
                    Ok(_) => TaskStatus::Succeeded,
                    // The program was not sent: the Run failed, whatever the bed's error.
                    Err(error) if matches!(op, MachineOp::SimulateBed) => TaskStatus::Failed(
                        MachineReason::SimulatorBedUnset { error: error.to_string() }.into(),
                    ),
                    Err(error) => machine_status(error),
                };
                self.finish_task(task, status);
                self.origin_done(task, &result);
                self.flow_restore_done(task, &result);
                self.machine_done(op, result, by_user);
            }
        }
    }

    // -----------------------------------------------------------------------------------------
    // Notices

    fn refuse(&mut self, availability: Availability) {
        let reason = availability.reason.unwrap_or_else(|| MachineReason::NotAvailable.into());
        self.refuse_with(reason);
    }

    /// Refuses the command being executed: its outcome says why, and the user's own commands
    /// show it as a notice.
    fn refuse_with(&mut self, reason: impl Into<Reason>) {
        let reason = reason.into();
        let user = self.exec.as_ref().is_none_or(|exec| exec.origin.is_user());
        if let Some(exec) = &mut self.exec {
            exec.refused = Some(reason.clone());
        }
        if user {
            self.notice(NoticeLevel::Warning, reason);
        }
    }

    // -----------------------------------------------------------------------------------------
    // Tasks and approvals

    /// A task for the command being executed (the user's when none is).
    fn new_task(&mut self, label: &str) -> TaskId {
        let origin = self.exec.as_ref().map(|exec| exec.origin.clone()).unwrap_or_default();
        let task = self.new_task_as(origin, label);
        if let Some(exec) = &mut self.exec
            && exec.task.is_none()
        {
            exec.task = Some(task);
        }
        task
    }

    fn new_task_as(&mut self, origin: Origin, label: &str) -> TaskId {
        let command = self.exec.as_ref().map(|exec| exec.command.clone());
        let id = TaskId(self.tasks.next);
        self.tasks.next += 1;
        self.tasks.started.insert(id, self.tasks.interrupts);
        let tasks = &mut self.state.tasks;
        let label = label.to_owned();
        tasks.push_back(TaskRecord { id, label, command, origin, status: TaskStatus::Running });
        while tasks.len() > TASK_CAPACITY {
            tasks.pop_front();
        }
        id
    }

    /// Starts `work`, doing `doing`, for the command being executed; for work the app starts
    /// itself, as the work it was asked by before, if any.
    fn start_work(&mut self, work: Work, doing: impl Into<Reason>) {
        let command = self.exec.as_ref().map(|exec| exec.command.clone());
        self.state.work.start(work, command, doing);
    }

    /// Starts `work`, doing `doing`, as `command` would have: work the app starts itself that a
    /// command also asks for (listing Fusion's designs once it connects, as Refresh does).
    fn start_work_as(&mut self, work: Work, command: Command, doing: impl Into<Reason>) {
        self.state.work.start(work, Some(command), doing);
    }

    fn end_work(&mut self, work: &Work) {
        self.state.work.end(work);
    }

    fn finish_task(&mut self, task: TaskId, status: TaskStatus) {
        self.tasks.started.remove(&task);
        if let Some(record) = self.state.tasks.iter_mut().find(|record| record.id == task) {
            record.status = status;
        }
    }

    fn notice(&mut self, level: NoticeLevel, message: impl Into<Reason>) {
        self.notice_with(level, message, |_| {});
    }

    /// A notice of `message`, which `set` gives its description, action, spinner or expiry
    /// ([`Cx::notice_with`]).
    pub(super) fn notice_with(
        &mut self,
        level: NoticeLevel,
        message: impl Into<Reason>,
        set: impl FnOnce(&mut Notice),
    ) {
        cx!(self).notice_with(level, message, set);
    }
}

impl Cx<'_> {
    fn spawn<F>(&self, future: F) -> JoinHandle<()>
    where
        F: std::future::Future<Output = ()> + Send + 'static,
    {
        self.runtime.spawn(future)
    }

    /// A notice of `message`, which `set` gives its description, action, spinner or expiry. The
    /// same notice (level, message, description and action) right after itself counts as a
    /// repeat.
    pub(super) fn notice_with(
        &mut self,
        level: NoticeLevel,
        message: impl Into<Reason>,
        set: impl FnOnce(&mut Notice),
    ) {
        let message = message.into();
        match level {
            NoticeLevel::Success | NoticeLevel::Info => log::info!("{message:?}"),
            NoticeLevel::Warning => log::warn!("{message:?}"),
            NoticeLevel::Error => log::error!("{message:?}"),
        }
        let mut notice = Notice::new(NoticeId(*self.next_notice), level, message);
        set(&mut notice);
        let notices = &mut self.state.notices;
        if let Some(last) = notices.back_mut()
            && last.level == notice.level
            && last.message == notice.message
            && last.description == notice.description
            && last.action == notice.action
            && last.action_label == notice.action_label
        {
            return;
        }
        notices.push_back(notice);
        *self.next_notice += 1;
        while notices.len() > NOTICE_CAPACITY {
            notices.pop_front();
        }
    }
}

fn empty_outline() -> Outline {
    Outline { name: "Untitled".into(), ..Outline::default() }
}

fn unix_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_millis() as u64)
}
