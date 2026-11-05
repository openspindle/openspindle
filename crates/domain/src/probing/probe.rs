//! A probing operation's NC and plan as its method writes them, and how a machine's probing NC
//! reads in a program's sections.

use openspindle_nc::block::NcBlock;
use serde::{Deserialize, Serialize};

use super::placement::ProbeStart;
use super::tasks::origin::params::OriginParams;

/// A probing operation's NC as a method writes it, and where a job pauses in it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProbeProgram {
    /// Newline-terminated NC.
    pub nc: String,
    /// One-based line of the pause to review what was measured; None when the job does not pause.
    pub review_line: Option<usize>,
}

/// What every planned probing operation has: its parameters, checked, and where it starts.
#[derive(Debug, Clone, PartialEq)]
pub struct ProbingPlan<P> {
    pub params: P,
    pub start: ProbeStart,
}

/// A planned height grid: its size, points and clearance and whether the job pauses to review
/// what it measured, checked, and where it starts. (The parameters keep the placement.)
pub type GridPlan = ProbingPlan<super::tasks::grid::params::GridParams>;

/// A planned 3D probing.
#[derive(Debug, Clone, PartialEq)]
pub struct OriginPlan {
    pub params: OriginParams,
    pub start: ProbeStart,
    /// The work Z the probe comes down to over the start first; None when the placement has none.
    pub height: Option<f64>,
}

/// How a program's sections see a machine's probing NC, in any NC file.
#[derive(Debug, Clone, Copy)]
pub struct ProbingSections {
    /// Whether a block probes a height grid.
    pub probes_grid: fn(&NcBlock) -> bool,
    /// The name of the touch-off a block starts with `tool` active, which tells which probe
    /// touches; None when it touches nothing.
    pub single_surface: fn(&NcBlock, Option<i64>) -> Option<String>,
    /// Whether a block continues a touch-off once one has started, such as another touch, setting
    /// work Z where it touched or lifting off.
    pub continues_single_surface: fn(&NcBlock) -> bool,
    /// Whether a block only waits for the moves before it, which a touch-off may start with.
    pub waits: fn(&NcBlock) -> bool,
}
