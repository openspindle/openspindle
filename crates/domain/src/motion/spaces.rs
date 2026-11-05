//! The index and time spaces a motion plan is read in, as types of their own so that the
//! compiler tells them apart: a line, a move and a time are each a number, of different things

use serde::{Deserialize, Serialize};

/// Compiled program line (= prepared, 1:1), 1-based; 0 = none.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SourceLine(pub u32);

/// plan.program.segments[i]; never a CompiledPlate.program index.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct MoveIndex(pub usize);

/// Plan clock: from the first move, 100 % override, timed dwells included, user waits excluded.
#[derive(Debug, Clone, Copy, Default, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PlanSeconds(pub f64);

pub const fn source_line(value: u32) -> SourceLine {
    SourceLine(value)
}

pub const fn move_index(value: usize) -> MoveIndex {
    MoveIndex(value)
}

pub const fn plan_seconds(value: f64) -> PlanSeconds {
    PlanSeconds(value)
}

pub type Vec3 = [f64; 3];

/// Moves [first, end).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveRange {
    pub first: MoveIndex,
    pub end: MoveIndex,
}

/// A point along a move, as a fraction of its length.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MovePoint {
    pub r#move: MoveIndex,
    pub fraction: f64,
}
