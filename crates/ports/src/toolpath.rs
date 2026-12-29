//! The toolpath port: a setup's NC program and the machine moves it makes.

use openspindle_reasons::Reason;
use std::fmt;
use std::ops::Range;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::machine::{FirmwareConfiguration, MachineSnapshot, SimulatedBed};
use crate::project::{Edit, OperationId, SetupId, WorkspaceDoc};

/// Identifies one plan of a setup: the same key means the same program and moves. A result whose
/// key is not the setup's current one is stale.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PlanKey(pub u64);

/// What a move is, as the machine makes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[repr(u8)]
pub enum MoveKind {
    /// G0.
    Rapid = 0,
    /// G1.
    Feed = 1,
    /// A segment of a G2 or G3 arc.
    Arc = 2,
    /// A probing move (G38.x), from where it starts to where it touched or stopped.
    Probe = 3,
}

/// How much a toolpath diagnostic matters: an Error keeps the setup from running.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DiagnosticLevel {
    Error,
    Warning,
}

/// What a diagnostic is about, so the views can point at it (the tree row, the inspector tab).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum DiagnosticSubject {
    /// The setup as a whole.
    #[default]
    Setup,
    /// Its setup: the work origin, its anchors, the assists.
    Assembly,
    Operation {
        operation: OperationId,
    },
    /// A tool number of the setup's tool table.
    Tool {
        number: i64,
    },
}

/// A change that fixes a diagnostic: what its button says, and the edit it makes (one `Batch`
/// for several).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct QuickFix {
    pub label: String,
    pub edit: Edit,
}

/// Where in the 3D view a diagnostic is: a point in work coordinates, mm, and the program's line
/// ranges (1-based, inclusive) at it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DiagnosticPlace {
    pub point: [f64; 3],
    pub lines: Vec<(u32, u32)>,
}

/// A problem the compiler or a design rule found in a setup's program, for the user to see.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ToolpathDiagnostic {
    pub level: DiagnosticLevel,
    pub message: Reason,
    /// The 1-based line of the program it is about, when it is about one.
    pub line: Option<u32>,
    /// The design rule that reported it (its id); None for the compiler's own.
    pub rule: Option<String>,
    pub subject: DiagnosticSubject,
    /// Where it is in the 3D view; empty when it is nowhere in particular.
    pub places: Vec<DiagnosticPlace>,
    /// The changes that fix it, in the order the views offer them.
    pub fixes: Vec<QuickFix>,
    /// The Run check that lists it.
    pub check: RunCheckGroup,
    /// Where its fix is made, as the Run checklist offers it; None leads to Prepare.
    pub action: Option<DiagnosticAction>,
    /// What resolves it, in words.
    pub suggestion: Option<String>,
}

/// The Run check a diagnostic counts under: the setup's program, its tools,
/// its operations, the project's design rules, or the setup against the connected machine.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RunCheckGroup {
    #[default]
    Program,
    Tools,
    Operations,
    DesignRules,
    Machine,
}

/// Where a diagnostic's fix is made (the domain's quick fix kinds): a place in
/// Prepare, a read from the machine, or the height map it applies.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum DiagnosticAction {
    /// Assign a tool to the setup's tool number (None: the implicit tool).
    AssignTool {
        number: Option<i64>,
    },
    EditOperation {
        operation: OperationId,
    },
    /// Change an operation's NC as a program rule offers.
    ResolveRule {
        operation: OperationId,
    },
    ReadAnchors,
    ShowHeightMap,
}

impl ToolpathDiagnostic {
    /// About the setup, from the compiler, nowhere in particular and without a fix.
    pub fn new(level: DiagnosticLevel, message: impl Into<Reason>, line: Option<u32>) -> Self {
        Self {
            level,
            message: message.into(),
            line,
            rule: None,
            subject: DiagnosticSubject::Setup,
            places: Vec::new(),
            fixes: Vec::new(),
            check: RunCheckGroup::Program,
            action: None,
            suggestion: None,
        }
    }
}

/// The program lines an operation makes, and its name, for the job's position and for hiding
/// one operation's moves.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OperationSpan {
    pub id: OperationId,
    pub name: String,
    /// 1-based, inclusive.
    pub first_line: u32,
    pub last_line: u32,
    /// What it sets the machine to as it runs; None when the provider does not say.
    pub settings: Option<OperationSettings>,
    /// Its probing reports contacts as one routine's (`ProbingTask::reports_contacts`), which a
    /// run of the program names after it (`RunRequest::contacts`).
    #[serde(default)]
    pub contacts: bool,
}

/// What an operation sets the machine to as it runs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct OperationSettings {
    /// The spindle's lowest and highest speed while it runs, rpm; None when it does not run.
    pub spindle: Option<[f64; 2]>,
    /// The lowest and highest feed of its feed moves, mm/min, or of its probing moves when it
    /// makes only those; None when it makes neither.
    pub feed: Option<[f64; 2]>,
    /// Whether the vacuum runs during its moves; None when that depends on a mode the setup
    /// leaves to the machine (or is otherwise unknown).
    pub vacuum: Option<bool>,
    /// Whether the spindle air blows during its moves; None as for `vacuum`.
    pub spindle_air: Option<bool>,
}

/// What a section of the program does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SectionKind {
    ToolChange,
    Probe,
    SingleSurface,
    Scan,
    Toolpath,
    Setup,
    End,
    Metadata,
    Pause,
    Message,
}

/// A section of the program (a toolpath of an operation, as its file names it), by its stable id.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SectionSpan {
    pub id: String,
    pub name: String,
    pub kind: SectionKind,
    /// The tool it runs with after its tool change (the T word's value); for a tool change, the
    /// tool it changes to.
    pub tool: Option<i64>,
    /// The index into `ToolpathData::operations` it belongs to.
    pub operation: u16,
    /// 1-based, inclusive.
    pub first_line: u32,
    pub last_line: u32,
}

/// What the program does at a line that its timeline marks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProgramEventKind {
    /// M3, or M4 counterclockwise.
    SpindleOn { counterclockwise: bool },
    /// M5.
    SpindleOff,
    /// M2 or M30.
    ProgramEnd,
}

/// A program event and its 1-based line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProgramEvent {
    pub line: u32,
    pub kind: ProgramEventKind,
}

/// Why the program pauses at a line.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PauseReason {
    /// The operation's Stop before.
    StopBefore,
    /// A height map review after probing a grid.
    Review,
    /// A pause the NC itself writes (M0, M1).
    Program,
}

/// A pause the compiler wrote or found in the program.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PausePoint {
    /// 1-based.
    pub line: u32,
    /// The index into `ToolpathData::operations` it belongs to.
    pub operation: u16,
    pub reason: PauseReason,
}

/// What a probing operation will probe, for the 3D view: its grid's points and the touches it
/// makes, work coordinates, mm.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProbePreview {
    pub operation: OperationId,
    /// The grid's samples, in the order they are probed.
    pub grid: Vec<[f64; 3]>,
    /// The grid's samples along X and along Y, both edges included (0 without a grid).
    pub columns: u32,
    pub rows: u32,
    /// The first move of each sample of `grid`, by index (one per sample).
    pub sample_moves: Vec<u32>,
    pub touches: Vec<ProbeTouch>,
}

/// One touch of a probing preview: where the probe starts towards the surface, and where it
/// should meet it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProbeTouch {
    pub from: [f64; 3],
    pub to: [f64; 3],
    /// The first move of the touch, by index.
    pub move_index: u32,
}

/// Moves a setup leaves out of its program, where they would be: a suppressed operation's, or
/// the suppressed parts of one, in work coordinates, mm.
#[derive(Clone, Debug, PartialEq)]
pub struct GhostPath {
    pub operation: OperationId,
    pub from: Arc<[[f32; 3]]>,
    pub to: Arc<[[f32; 3]]>,
    pub kind: Arc<[MoveKind]>,
}

/// The paths (parts) of an operation's toolpath that can be suppressed one by one (a PCB
/// operation's), and which it suppresses. `points`, `centers`, `suppressed`, `bounds` and `cuts`
/// are index-aligned: entry `i` is part `i`, in program order.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct OperationParts {
    pub operation: OperationId,
    /// Where suppressing each part keeps it (its middle, to the micrometre), program X and Y: what
    /// `Edit::OperationSuppressParts` takes.
    pub points: Vec<[f64; 2]>,
    /// Each part's middle, program X and Y, mm.
    pub centers: Vec<[f64; 2]>,
    pub suppressed: Vec<bool>,
    /// The operation's kept points that match no part; they stay until all are cleared.
    pub unmatched: Vec<[f64; 2]>,
    /// Each part's cuts' X and Y bounds, `[min, max]`, program coordinates, mm: where picking a
    /// path looks for it.
    #[serde(default)]
    pub bounds: Vec<[[f64; 2]; 2]>,
    /// Each part's cuts, program X and Y, mm: two points (four numbers) per cut, which picking a
    /// path measures the pointer against.
    #[serde(default)]
    pub cuts: Vec<Arc<[f32]>>,
}

/// A setup's program and its moves, struct-of-arrays: index `i` of `from`, `to`, `kind` and `line`
/// is move `i`, in the order the machine makes them. Positions are work coordinates, millimetres.
#[derive(Clone)]
pub struct ToolpathData {
    pub key: PlanKey,
    /// The NC program the moves are made from, as Run sends it and the G-code listing shows it.
    pub program: Arc<str>,
    pub from: Arc<[[f32; 3]]>,
    pub to: Arc<[[f32; 3]]>,
    pub kind: Arc<[MoveKind]>,
    /// The 1-based line of `program` each move comes from.
    pub line: Arc<[u32]>,
    /// What is on the bed as this plan places it, in the machine's coordinates, for a simulator
    /// to probe against before Run; None when the provider cannot place it.
    pub simulated_bed: Option<SimulatedBed>,
    /// What the compiler and the design rules found, in their order. Run is refused while any
    /// is an Error.
    pub diagnostics: Vec<ToolpathDiagnostic>,
    /// The index into `operations` of the operation each move belongs to, one per move; empty
    /// when the provider does not say.
    pub operation: Arc<[u16]>,
    /// The setup's operations as the program makes them, in program order.
    pub operations: Arc<[OperationSpan]>,
    /// The program's sections, in program order.
    pub sections: Arc<[SectionSpan]>,
    /// The 1-based lines where the program pauses (before an operation, a tool change).
    pub pauses: Arc<[u32]>,
    /// The program's pauses with why each is there, in line order.
    pub pause_points: Arc<[PausePoint]>,
    /// What the setup's probing operations will probe.
    pub probing: Arc<[ProbePreview]>,
    /// What the setup leaves out of its program, for the 3D view to draw faint.
    pub ghosts: Arc<[GhostPath]>,
    /// The paths of the operations whose toolpath has parts, in operation order.
    pub parts: Arc<[OperationParts]>,
    /// The tool the program changes to before it starts the spindle, as the machine reads the
    /// program; None when it starts the spindle first or never changes tools (Keep T).
    pub first_tool_change: Option<i32>,
    /// The 1-based lines of `program` that run, up to and with its end, in order: the timeline's
    /// steps.
    pub steps: Arc<[u32]>,
    /// What the program does on those lines that its timeline marks, in line order.
    pub events: Arc<[ProgramEvent]>,
    /// The moves as the 3D view draws them.
    pub drawn: DrawnMoves,
}

/// Whether `values` hold one value over `run`.
fn uniform<T: PartialEq>(values: &[T], run: &Range<usize>) -> bool {
    values.get(run.clone()).is_some_and(|run| run.windows(2).all(|pair| pair[0] == pair[1]))
}

/// The moves as the 3D view draws them: each drawn move stands for a run of consecutive moves of
/// one kind and one operation whose ends lie within a tolerance of its straight line, from where
/// the run's first move starts to where its last ends. Index `d` of each array is drawn move `d`.
#[derive(Clone, Debug)]
pub struct DrawnMoves {
    pub from: Arc<[[f32; 3]]>,
    pub to: Arc<[[f32; 3]]>,
    pub kind: Arc<[MoveKind]>,
    /// The operation (an index into `ToolpathData::operations`) of each; empty when the moves'
    /// are not said.
    pub operation: Arc<[u16]>,
    /// The first move each stands for, rising from 0: drawn move `d` stands for the moves from
    /// `first[d]` up to the next one's first (the last up to the moves' end).
    pub first: Arc<[u32]>,
    /// How many moves they stand for together.
    moves: usize,
}

impl DrawnMoves {
    /// Each of `data`'s moves drawn as itself.
    fn one_to_one(data: &ToolpathData) -> Self {
        Self {
            from: Arc::clone(&data.from),
            to: Arc::clone(&data.to),
            kind: Arc::clone(&data.kind),
            operation: Arc::clone(&data.operation),
            first: (0..data.len()).map(|i| u32::try_from(i).unwrap_or(u32::MAX)).collect(),
            moves: data.len(),
        }
    }

    /// `data`'s moves drawn as `runs`: ranges of its moves, in order, together all of them, each of
    /// one kind and one operation.
    fn of_runs(data: &ToolpathData, runs: &[Range<usize>]) -> Result<Self, ToolpathError> {
        let mut next = 0;
        for run in runs {
            if run.start != next || run.is_empty() || run.end > data.len() {
                return Err(ToolpathError::Failed(
                    "the drawn moves do not stand for every move once, in order".into(),
                ));
            }
            if !uniform(&data.kind, run) || (!data.operation.is_empty() && !uniform(&data.operation, run)) {
                return Err(ToolpathError::Failed(
                    "a drawn move stands for moves of two kinds or operations".into(),
                ));
            }
            next = run.end;
        }
        if next != data.len() {
            return Err(ToolpathError::Failed(
                "the drawn moves do not stand for every move once, in order".into(),
            ));
        }
        Ok(Self {
            from: runs.iter().map(|run| data.from[run.start]).collect(),
            to: runs.iter().map(|run| data.to[run.end - 1]).collect(),
            kind: runs.iter().map(|run| data.kind[run.start]).collect(),
            operation: match data.operation.is_empty() {
                true => Arc::from(Vec::new()),
                false => runs.iter().map(|run| data.operation[run.start]).collect(),
            },
            first: runs.iter().map(|run| u32::try_from(run.start).unwrap_or(u32::MAX)).collect(),
            moves: data.len(),
        })
    }

    /// The number of drawn moves.
    pub fn len(&self) -> usize {
        self.from.len()
    }

    pub fn is_empty(&self) -> bool {
        self.from.is_empty()
    }

    /// The drawn move that stands for move `index` (the last for one past the end).
    pub fn drawn_of(&self, index: usize) -> usize {
        let index = u32::try_from(index).unwrap_or(u32::MAX);
        self.first.partition_point(|&first| first <= index).saturating_sub(1)
    }

    /// The moves drawn move `drawn` stands for.
    pub fn moves_of(&self, drawn: usize) -> Range<usize> {
        let start = self.first.get(drawn).map_or(self.moves, |&first| first as usize);
        let end = self.first.get(drawn + 1).map_or(self.moves, |&first| first as usize);
        start..end
    }

    /// The drawn moves that stand for some of moves `moves`.
    pub fn drawn_range(&self, moves: Range<usize>) -> Range<usize> {
        if moves.is_empty() {
            return 0..0;
        }
        self.drawn_of(moves.start)..self.drawn_of(moves.end - 1) + 1
    }
}

impl ToolpathData {
    /// Checks that every array has one entry per move.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        key: PlanKey,
        program: Arc<str>,
        from: Arc<[[f32; 3]]>,
        to: Arc<[[f32; 3]]>,
        kind: Arc<[MoveKind]>,
        line: Arc<[u32]>,
        simulated_bed: Option<SimulatedBed>,
        diagnostics: Vec<ToolpathDiagnostic>,
    ) -> Result<Self, ToolpathError> {
        let moves = from.len();
        if to.len() != moves || kind.len() != moves || line.len() != moves {
            return Err(ToolpathError::Failed(format!(
                "move arrays differ in length (from {moves}, to {}, kind {}, line {})",
                to.len(),
                kind.len(),
                line.len()
            )));
        }
        Ok(Self {
            key,
            program,
            from,
            to,
            kind,
            line,
            simulated_bed,
            diagnostics,
            operation: Arc::from(Vec::new()),
            operations: Arc::from(Vec::new()),
            sections: Arc::from(Vec::new()),
            pauses: Arc::from(Vec::new()),
            pause_points: Arc::from(Vec::new()),
            probing: Arc::from(Vec::new()),
            ghosts: Arc::from(Vec::new()),
            parts: Arc::from(Vec::new()),
            first_tool_change: None,
            steps: Arc::from(Vec::new()),
            events: Arc::from(Vec::new()),
            drawn: DrawnMoves {
                from: Arc::from(Vec::new()),
                to: Arc::from(Vec::new()),
                kind: Arc::from(Vec::new()),
                operation: Arc::from(Vec::new()),
                first: Arc::from(Vec::new()),
                moves: 0,
            },
        }
        .drawn_one_to_one())
    }

    /// With each move drawn as itself.
    fn drawn_one_to_one(self) -> Self {
        let drawn = DrawnMoves::one_to_one(&self);
        Self { drawn, ..self }
    }

    /// With its moves drawn as `runs` (`DrawnMoves`): ranges of moves, in order, together every
    /// move, each of one kind and one operation.
    pub fn with_drawn(self, runs: &[Range<usize>]) -> Result<Self, ToolpathError> {
        let drawn = DrawnMoves::of_runs(&self, runs)?;
        Ok(Self { drawn, ..self })
    }

    /// With each move's operation and the operations' spans; `operation` has one entry per move
    /// (or none), each an index into `operations`.
    pub fn with_operations(
        self,
        operation: Arc<[u16]>,
        operations: Arc<[OperationSpan]>,
        sections: Arc<[SectionSpan]>,
    ) -> Result<Self, ToolpathError> {
        if !operation.is_empty() && operation.len() != self.len() {
            return Err(ToolpathError::Failed(format!(
                "{} moves but {} operation entries",
                self.len(),
                operation.len()
            )));
        }
        if operation.iter().any(|&index| usize::from(index) >= operations.len()) {
            return Err(ToolpathError::Failed("a move names an operation the plan does not have".into()));
        }
        Ok(Self { operation, operations, sections, ..self }.drawn_one_to_one())
    }

    /// With the paths of its operations that have parts.
    pub fn with_parts(self, parts: Arc<[OperationParts]>) -> Self {
        Self { parts, ..self }
    }

    /// With the program's pauses and its probing previews.
    pub fn with_pauses_and_probing(self, pauses: Arc<[u32]>, probing: Arc<[ProbePreview]>) -> Self {
        Self { pauses, probing, ..self }
    }

    /// With what the setup leaves out of its program.
    pub fn with_ghosts(self, ghosts: Arc<[GhostPath]>) -> Self {
        Self { ghosts, ..self }
    }

    /// With the program's pauses and why each is there; `operation` indexes `operations`.
    pub fn with_pause_points(self, pause_points: Arc<[PausePoint]>) -> Result<Self, ToolpathError> {
        if pause_points.iter().any(|point| usize::from(point.operation) >= self.operations.len()) {
            return Err(ToolpathError::Failed("a pause names an operation the plan does not have".into()));
        }
        Ok(Self { pause_points, ..self })
    }

    /// With the tool the program changes to first.
    pub fn with_first_tool_change(self, first_tool_change: Option<i32>) -> Self {
        Self { first_tool_change, ..self }
    }

    /// With the program's steps and the events on them.
    pub fn with_steps(self, steps: Arc<[u32]>, events: Arc<[ProgramEvent]>) -> Self {
        Self { steps, events, ..self }
    }

    /// The program line of drawn move `drawn`: its first move's.
    pub fn drawn_line(&self, drawn: usize) -> Option<u32> {
        self.drawn.first.get(drawn).and_then(|&first| self.line.get(first as usize).copied())
    }

    /// The number of moves.
    pub fn len(&self) -> usize {
        self.from.len()
    }

    pub fn is_empty(&self) -> bool {
        self.from.is_empty()
    }
}

impl fmt::Debug for ToolpathData {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ToolpathData")
            .field("key", &self.key)
            .field("program_bytes", &self.program.len())
            .field("moves", &self.len())
            .field("simulated_bed", &self.simulated_bed)
            .field("diagnostics", &self.diagnostics.len())
            .finish()
    }
}

/// What a plan's times are estimated from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TimingBasis {
    /// The motion settings in the connected machine's own configuration file.
    MachineConfiguration,
    /// The motion settings the setup's machine's firmware builds in, as its machine definition holds them.
    FirmwareDefaults,
}

/// When each of a plan's moves starts and how long it takes, as the setup's machine's planner
/// runs them at 100 %: rates capped by its axes, acceleration, junctions, dwells, spindle delays
/// and its firmware's own moves, but no wait for the user (a manual tool change, a pause).
#[derive(Clone, Debug, PartialEq)]
pub struct MoveTiming {
    /// Seconds from the program's start, one per move, rising.
    pub start_s: Arc<[f32]>,
    /// Seconds each move takes, one per move; the time from one move's end to the next's start is
    /// the machine standing still before the next.
    pub duration_s: Arc<[f32]>,
    pub total_s: f32,
    pub basis: TimingBasis,
}

/// The connected machine a plan may be timed by: its model and its configuration file as read.
#[derive(Clone, Copy, Debug)]
pub struct TimingMachine<'a> {
    pub model: &'a str,
    pub configuration: &'a FirmwareConfiguration,
}

/// Why a setup has no toolpath.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ToolpathError {
    /// The document was made by another engine.
    #[error("the document is not one this toolpath provider reads")]
    ForeignDoc,
    #[error("no setup {0}")]
    NoSetup(SetupId),
    /// The setup has nothing to machine.
    #[error("the setup has no operations to machine")]
    Empty,
    #[error("{0}")]
    Failed(String),
}

/// Compiles setups to programs and moves.
pub trait ToolpathProvider: Send + Sync {
    /// The setup's current plan key; cheap, for the UI thread. None when there is nothing to
    /// compute. It identifies the program only: what the program is made of, not what is
    /// checked apart from it (`reference_diagnostics`).
    fn key(&self, doc: &WorkspaceDoc, plate: &SetupId) -> Option<PlanKey>;
    /// The setup's plan, under the key `key` gives. Blocking: run it in `spawn_blocking`.
    fn compute(&self, doc: &WorkspaceDoc, plate: &SetupId) -> Result<Arc<ToolpathData>, ToolpathError>;
    /// What the setup's references find that its plan key leaves out: where it places the
    /// project's part, and the part. Cheap, for the UI thread; asked again on every change.
    fn reference_diagnostics(&self, _doc: &WorkspaceDoc, _plate: &SetupId) -> Vec<ToolpathDiagnostic> {
        Vec::new()
    }
    /// What Run's rules find of the setup (None: no setup) against the connected machine, as
    /// diagnostics: the setup chain's as Program, the rest as Machine. Cheap: the UI thread calls
    /// it when its inputs change.
    fn run_failures(
        &self,
        _doc: &WorkspaceDoc,
        _plate: Option<&SetupId>,
        _machine: &MachineSnapshot,
    ) -> Vec<ToolpathDiagnostic> {
        Vec::new()
    }
    /// When each of `data`'s moves starts as the setup's machine runs them: by `machine`'s
    /// configuration when it is given and of the setup's kind of machine, else by its firmware's
    /// defaults. None when the setup's machine has no motion model, or `data` is not the setup's
    /// current plan. Blocking: run it in `spawn_blocking`.
    fn timing(
        &self,
        _doc: &WorkspaceDoc,
        _plate: &SetupId,
        _data: &ToolpathData,
        _machine: Option<TimingMachine<'_>>,
    ) -> Option<MoveTiming> {
        None
    }
}
