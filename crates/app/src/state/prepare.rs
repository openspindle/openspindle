//! The Prepare page's view state: the selection, the tree's search, arranging, whether the
//! design rules' results show, and the interactive flow on show.

use std::sync::Arc;

use std::time::Instant;

use openspindle_ports::{
    FlowDraft, FlowSubject, InspectionReport, InspectionRun, InteractiveProgram, InteractiveSpec, ItemRef,
    ParamKey, ParamValue, Reason, ToolpathData, TouchRun, WorkspaceDoc,
};

use crate::command::{ArrangeTool, MoveAlong, PickHover, PickMode, SetupEntity};
use crate::policy::{Origin, TaskId};

#[derive(Clone, Debug)]
pub struct PrepareView {
    /// What is selected besides the setup, in the order it was selected.
    pub selection: Vec<ItemRef>,
    pub search: String,
    pub arrange: ArrangeTool,
    pub move_along: MoveAlong,
    pub snap: bool,
    pub design_rules: bool,
    /// What a click in the 3D view picks, while picking.
    pub picking: Option<PickMode>,
    /// What a click would pick now, while picking (transient).
    pub pick_hover: Option<PickHover>,
    /// The face, edge or vertex the 3D view selected, with its model in `selection`.
    pub entity: Option<SetupEntity>,
    /// The interactive flow on show, at most one.
    pub flow: Option<Flow>,
}

impl Default for PrepareView {
    /// Moves snap to points until snapping is turned off.
    fn default() -> Self {
        Self {
            selection: Vec::new(),
            search: String::new(),
            arrange: ArrangeTool::default(),
            move_along: MoveAlong::default(),
            snap: true,
            design_rules: false,
            picking: None,
            pick_hover: None,
            entity: None,
            flow: None,
        }
    }
}

/// An interactive flow: a guided run of one subject, step by step (`FlowCmd`). Its spec is the
/// engine's; the app's step machine is the same for every flow.
#[derive(Clone, Debug)]
pub struct Flow {
    /// A new one per Start.
    pub id: u64,
    pub subject: FlowSubject,
    pub spec: Arc<InteractiveSpec>,
    /// The step on show: an index into its steps (`Flow::steps`).
    pub step: usize,
    pub draft: FlowDraft,
    /// A bed point picked in the 3D view, waiting for its confirm (Move or Cancel).
    pub picked: Option<[f64; 3]>,
    /// The picked point's machine position (`TableOnMachine::to_machine`), set and cleared with
    /// `picked`; None while picked when the setup's table is not known on the machine.
    pub picked_machine: Option<[f64; 3]>,
    /// The name to store the run's result under.
    pub store_as: Option<String>,
    /// Override WCS: whether the run leaves the machine's work offset where its routine sets it
    /// (as the operation keeps it, and always where its method cannot only measure:
    /// `InteractiveSpec::override_forced`); off puts the one from before the run back after it
    /// (`FlowRun::Restoring`).
    pub set_work_offset: bool,
    /// The tool Next sent the machine's tool change for on the Tool step: the flow goes on once
    /// the machine holds it.
    pub loading: Option<i64>,
    pub run: FlowRun,
    /// The flow's run as the Prepare view draws it in place of its setup's toolpath.
    pub preview: FlowPreview,
    /// What `run` was compiled for, and the document `spec` was built from.
    pub(crate) compiled: Option<CompileKey>,
    pub(crate) spec_doc: WorkspaceDoc,
}

impl Flow {
    /// Its steps, in order: the probe, the choice where its spec offers one, the probe brought
    /// to the start, the values, and Run.
    pub fn steps(&self) -> Vec<StepKind> {
        let choose = (!self.spec.choices.is_empty()).then_some(StepKind::Choose);
        [
            Some(StepKind::Tool),
            choose,
            Some(StepKind::Position),
            Some(StepKind::Parameters),
            Some(StepKind::Run),
        ]
        .into_iter()
        .flatten()
        .collect()
    }

    /// The kind of the step on show.
    pub fn step_kind(&self) -> Option<StepKind> {
        self.steps().get(self.step).copied()
    }

    /// A parameter's value as the flow has it: changed in the flow, else the operation's.
    pub fn value(&self, key: &ParamKey) -> Option<&ParamValue> {
        self.draft
            .value(key)
            .or_else(|| self.spec.parameters.iter().find(|row| row.key == *key).map(|row| &row.value))
    }

    /// Whether its run is under way, or the work offset from before it is being put back: Cancel
    /// gives way to Stop.
    pub fn running(&self) -> bool {
        matches!(self.run, FlowRun::Running { .. } | FlowRun::Restoring(_) | FlowRun::Touching(_))
    }
}

/// The kinds of step a flow is made of. Each has one generic panel and one rule for going on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StepKind {
    /// The machine holds the required tool, or the user changes or sets it.
    Tool,
    /// One of the spec's choices (the four corners for outside corner).
    Choose,
    /// The user brings the tool to the start: jog, Go to, Pick.
    Position,
    /// The flow's parameter rows (travel distances…).
    Parameters,
    /// A summary, the optional name to store the result under, and Run.
    Run,
}

/// Where a flow's run is: compiled for its draft and checked against the connected machine's
/// dialect, then run as a job, then ended.
#[derive(Clone, Debug, PartialEq)]
pub enum FlowRun {
    /// Nothing is compiled for the flow as it is.
    Idle,
    /// Its program is being compiled and checked.
    Compiling,
    /// Compiled and checked for this connection: Run can send it.
    Ready {
        program: InteractiveProgram,
        connection: Option<String>,
    },
    /// Why its program cannot run: the compile's or the dialect's refusal.
    Refused(Reason),
    /// Its touches, made for the flow as it is (`FlowRunMode::Touches`), for this connection:
    /// Run sends them one by one.
    Touches {
        touches: Arc<InspectionRun>,
        connection: Option<String>,
    },
    /// Sending its touches one by one.
    Touching(Box<Touching>),
    /// Running as the machine's job `request` (its RunRequest id), sent by `task` for `origin`
    /// (the Run click's). `before`: the machine's work offset (G54, machine coordinates) right
    /// before it, to put back after it; None when the run keeps the one it sets.
    Running {
        request: String,
        task: TaskId,
        origin: Origin,
        before: Option<[f64; 3]>,
    },
    /// The run found its result; the work offset from before it is being put back.
    Restoring(Restoring),
    Done(Result<FlowOutcome, Reason>),
}

/// Putting the work offset from before a run back after it: one SetWorkOffset, sent once the
/// machine takes it, then checked against the work offset it reports.
#[derive(Clone, Debug, PartialEq)]
pub struct Restoring {
    pub outcome: FlowOutcome,
    /// The work offset from before the run, machine coordinates.
    pub before: [f64; 3],
    pub origin: Origin,
    /// When the run ended, and the SetWorkOffset once sent.
    pub since: Instant,
    pub task: Option<TaskId>,
    /// When the machine answered the SetWorkOffset; the telemetry is checked from then on.
    pub answered: Option<Instant>,
}

/// What a finished run found.
#[derive(Clone, Debug, PartialEq)]
pub struct FlowOutcome {
    /// The machine's work offset after it, in machine coordinates.
    pub work_offset: Option<[f64; 3]>,
    /// Whether the work offset from before it was put back, or why not; None when it was not to
    /// be (Override WCS on, or no work offset before).
    pub restored: Option<Result<(), Reason>>,
    /// What an inspection sent touch by touch measured.
    pub inspection: Option<InspectionReport>,
    /// Where the setup plans its work origin on the machine, machine coordinates, which a run
    /// that keeps the work offset (Override WCS off) compares what it found with; None where the
    /// setup's anchors and tool setter were not read from its device.
    pub planned: Option<[f64; 3]>,
}

/// Where a run sent touch by touch is: each touch is a probe touch of its own (fast, then slow
/// from the back-off), each side touch reached by a move up to the clearance height and over to
/// its start, then a move up at the end. One command at a time, under the Run click's origin,
/// holding the in-flight gate (`task`) until it ends; nothing is retried, and nothing is sent
/// once a Stop, Disconnect, Connect or Reset came (`stops`) or a step failed (`ended`). It never
/// sets or touches the work offset.
#[derive(Clone, Debug)]
pub struct Touching {
    /// Its touches, and what their answers found so far.
    pub run: TouchRun,
    pub origin: Origin,
    /// The run's task, the machine's in-flight request while it goes.
    pub task: TaskId,
    /// The document and draft it was made with, which its result is measured with.
    pub(crate) doc: WorkspaceDoc,
    pub(crate) draft: FlowDraft,
    /// The Stop count when Run was pressed.
    pub(crate) stops: u64,
    /// Whether the step's command is out, waiting for its answer.
    pub sending: bool,
    /// Why it ends: nothing more is sent, and it ends once no command is out.
    pub ended: Option<Reason>,
    /// When the last step was answered.
    pub(crate) answered: Option<Instant>,
}

impl PartialEq for Touching {
    fn eq(&self, other: &Self) -> bool {
        self.run == other.run
            && self.origin == other.origin
            && self.task == other.task
            && self.doc.same(&other.doc)
            && self.draft == other.draft
            && self.stops == other.stops
            && self.sending == other.sending
            && self.ended == other.ended
            && self.answered == other.answered
    }
}

/// The flow's preview: the moves its run would make from where the probe is, made off the UI
/// thread, at most one at a time.
#[derive(Clone, Debug, Default)]
pub struct FlowPreview {
    /// The latest made; None while there is none (not connected, or it could not be made).
    pub data: Option<Arc<ToolpathData>>,
    /// What the latest started was made for.
    pub(crate) key: Option<PreviewKey>,
    pub(crate) making: bool,
}

/// What a preview is made for: the document, the draft, the step and where the probe starts.
#[derive(Clone, Debug)]
pub(crate) struct PreviewKey {
    pub(crate) doc: WorkspaceDoc,
    pub(crate) draft: FlowDraft,
    pub(crate) step: usize,
    pub(crate) from: [f64; 3],
}

/// What a flow's program was compiled for: the document, the draft and the connection its
/// dialect check answered for.
#[derive(Clone, Debug)]
pub(crate) struct CompileKey {
    pub(crate) doc: WorkspaceDoc,
    pub(crate) draft: FlowDraft,
    pub(crate) connection: Option<String>,
}

impl CompileKey {
    pub(crate) fn same(&self, other: &Self) -> bool {
        self.doc.same(&other.doc) && self.draft == other.draft && self.connection == other.connection
    }
}

impl super::AppState {
    /// Where the flow's operation starts, as its setup's program has it: where its first probing
    /// move begins, in the program's work coordinates and on the bed. None for a strategy's run
    /// (no operation of the setup), an operation the program leaves out, before the program is
    /// ready, or where the setup cannot place its WCS.
    pub fn flow_start(&self) -> Option<FlowStart> {
        let flow = self.prepare.flow.as_ref()?;
        let operation = flow.subject.operation()?;
        let plate = self.workspace.outline.setup(flow.subject.setup())?;
        let data = self.toolpaths.get(&plate.id)?.ready()?;
        let index = u16::try_from(data.operations.iter().position(|span| &span.id == operation)?).ok()?;
        let probing = |kind: openspindle_ports::SectionKind| {
            use openspindle_ports::SectionKind::{Probe, Scan, SingleSurface};
            matches!(kind, Probe | SingleSurface | Scan)
        };
        let first_line = data
            .sections
            .iter()
            .filter(|section| section.operation == index && probing(section.kind))
            .map(|section| section.first_line)
            .min()?;
        let move_index = (0..data.len()).find(|&i| {
            data.operation.get(i) == Some(&index) && data.line.get(i).is_some_and(|&line| line >= first_line)
        })?;
        let work = data.from.get(move_index)?.map(f64::from);
        Some(FlowStart { work, table: plate.wcs?.apply(work) })
    }
}

/// Where a flow's operation starts (`AppState::flow_start`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FlowStart {
    /// In the program's work coordinates (WCS).
    pub work: [f64; 3],
    /// In the setup's table coordinates.
    pub table: [f64; 3],
}
