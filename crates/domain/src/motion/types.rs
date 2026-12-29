//! A motion plan: the moves a machine makes for a setup's program and when each runs, and the
//! queries on it.

use serde::{Deserialize, Serialize};

use super::limits::MachineLimits;
use super::spaces::{MoveIndex, MovePoint, MoveRange, PlanSeconds, SourceLine, Vec3};
use openspindle_nc::gcode::{GCodeProgram, Point3};

/// The kinds of move a plan's `kind` holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MoveKinds {
    pub rapid: MoveKind,
    pub feed: MoveKind,
    pub arc: MoveKind,
    pub probe: MoveKind,
}

pub const MOVE_KIND: MoveKinds = MoveKinds { rapid: 0, feed: 1, arc: 2, probe: 3 };
/// One of `MOVE_KIND`'s values.
pub type MoveKind = u8;

/// The frames a plan's `frame` holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MoveFrames {
    pub work: MoveFrame,
    pub machine: MoveFrame,
}

/// Placed by WPos | by MPos.
pub const MOVE_FRAME: MoveFrames = MoveFrames { work: 0, machine: 1 };
/// One of `MOVE_FRAME`'s values.
pub type MoveFrame = u8;

/// A tool the machine does not report, or that the plan cannot tell.
pub const UNKNOWN_TOOL: i32 = -2;

/// What the machine waits for at a checkpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CheckpointKind {
    ToolWait,
    Pause,
}

/// Where the machine waits for the user: after a move, until a tool is changed or a pause
/// resumed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Checkpoint {
    /// the machine waits after this move ends
    pub after: MoveIndex,
    pub kind: CheckpointKind,
    pub line: SourceLine,
    /// tool-wait: the tool asked for
    pub tool: Option<i64>,
}

/// A plan's moves as its timing reads them.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TimingInput {
    pub count: usize,
    /// count*3, plan coordinates
    pub from: Vec<f32>,
    pub to: Vec<f32>,
    pub kind: Vec<u8>,
    pub line: Vec<u32>,
    /// requested mm/min before caps (program M220 included)
    pub rate: Vec<f32>,
    /// 0: probe search
    pub overridable: Vec<u8>,
    pub drain_before: Vec<u8>,
    /// s
    pub dwell_before: Vec<f32>,
    /// s
    pub dwell_after_last: f64,
}

/// When each of a plan's moves starts, how long it takes and how fast it goes.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PlanTiming {
    /// PlanSeconds of each move's start
    pub start: Vec<f64>,
    pub duration: Vec<f32>,
    /// mm/s
    pub entry: Vec<f32>,
    pub cruise: Vec<f32>,
    pub exit: Vec<f32>,
    /// mm/s²
    pub accel: Vec<f32>,
    /// mm/min after caps: the F: value at 100 %
    pub nominal: Vec<f32>,
    pub total: f64,
}

/// A work offset shift from a move on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlanShift {
    pub from: MoveIndex,
    pub shift: Vec3,
}

/// The moves a machine makes for a setup's program, with what it reports during each and when
/// each runs: built once per program, setup and limits, and never changed.
#[derive(Debug, Clone)]
pub struct MotionPlan {
    /// machine definition|setup hash|limits.key|source hash (cyrb53)
    pub key: String,
    /// machine program; segments[i] is move i (viewer draws it)
    pub program: GCodeProgram,
    pub count: usize,
    pub from: Vec<f32>,
    pub to: Vec<f32>,
    pub length: Vec<f32>,
    pub kind: Vec<u8>,
    pub routine: Vec<u8>,
    pub frame: Vec<u8>,
    pub overridable: Vec<u8>,
    pub drain_before: Vec<u8>,
    pub line: Vec<u32>,
    /// -1 none
    pub probe_point: Vec<i32>,
    /// drawn tool
    pub tool: Vec<i32>,
    pub report_line: Vec<u32>,
    pub report_tool: Vec<i32>,
    pub report_target: Vec<i32>,
    pub timing: PlanTiming,
    pub checkpoints: Vec<Checkpoint>,
    pub shifts: Vec<PlanShift>,
    pub work_z_from: MoveIndex,
    pub limits: MachineLimits,
}

/// Where a point lies along a move, and how far from it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MoveProjection {
    pub fraction: f64,
    pub distance: f64,
}

/// Queries on a plan: between its times, moves, lines and points.
pub trait PlanIndex {
    fn plan(&self) -> &MotionPlan;
    fn duration(&self) -> PlanSeconds;
    /// in a dwell before i: i−1 at 1
    fn at(&self, time: PlanSeconds) -> MovePoint;
    /// via kinematics, not linear; `fraction` None is the move's start
    fn time_of(&self, r#move: MoveIndex, fraction: Option<f64>) -> PlanSeconds;
    fn point_of(&self, r#move: MoveIndex, fraction: f64) -> Point3;
    fn point_at(&self, time: PlanSeconds) -> Point3;
    /// mm/s at 100 %; 0 in dwells
    fn speed_at(&self, time: PlanSeconds) -> f64;
    fn first_move_from(&self, line: SourceLine) -> MoveIndex;
    /// a feed block the P: line reports
    fn reports_own_line(&self, r#move: MoveIndex) -> bool;
    /// The moves whose reported line is `line` (contiguous)
    fn reporting(&self, line: SourceLine) -> MoveRange;
    fn line_at_bytes(&self, fraction: f64) -> SourceLine;
    fn near(&self, point: Point3, radius: f64, within: MoveRange, limit: usize) -> Vec<MoveIndex>;
    fn project(&self, r#move: MoveIndex, point: Point3) -> MoveProjection;
    fn next_touch(&self, from: MoveIndex) -> Option<MoveIndex>;
    fn ahead_end(&self, time: PlanSeconds, seconds: f64) -> MoveIndex;
    fn checkpoint_after(&self, r#move: MoveIndex) -> Option<Checkpoint>;
    fn next_checkpoint(&self, time: PlanSeconds) -> Option<Checkpoint>;
    /// work move point = WPos + shift_at(move)
    fn shift_at(&self, r#move: MoveIndex) -> Vec3;
}
