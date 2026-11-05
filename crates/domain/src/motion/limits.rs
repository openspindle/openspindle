//! How fast a machine moves and where it stops between moves, as its firmware's planner has it
//!
//! Nothing of the domain imported, so the Z1 simulator can use it as it is.

use serde::{Deserialize, Serialize};

/// How long the spindle takes to start and to stop, s.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpindleDelay {
    pub on: f64,
    pub off: f64,
}

/// A machine's motion limits, from its configuration or its machine definition's defaults.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MachineLimits {
    /// "<machine definition id>:defaults" | "<machine definition id>:config:<revision>"
    pub key: String,
    /// default_seek_rate, mm/min
    pub seek: f64,
    /// default_feed_rate, mm/min
    pub feed: f64,
    /// min(<a>_max_rate, <x>_axis_max_speed), mm/min
    pub axis_rate: [f64; 3],
    /// max_speed (mm/min); None if unset/≤0
    pub path_rate: Option<f64>,
    /// mm/s²
    pub acceleration: f64,
    /// <a>_acceleration; z_acceleration fallback
    pub axis_acceleration: [Option<f64>; 3],
    /// mm
    pub junction_deviation: f64,
    pub z_junction_deviation: Option<f64>,
    /// minimum_planner_speed, mm/s
    pub minimum_speed: f64,
    /// planner_queue_size
    pub queue_size: usize,
    /// queue_delay_time_ms / 1000
    pub queue_delay: f64,
    /// mm_per_line_segment, 0 = none
    pub line_segment: f64,
    /// mm_per_arc_segment
    pub arc_segment: f64,
    /// mm_max_arc_error
    pub arc_error: f64,
    /// s
    pub spindle_delay: SpindleDelay,
}

/// A word of an NC block: its letter, upper case, and its value.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct NcWordLike {
    pub letter: char,
    pub value: f64,
}

impl From<&openspindle_nc::block::NcWord> for NcWordLike {
    fn from(word: &openspindle_nc::block::NcWord) -> Self {
        Self { letter: word.letter, value: word.value }
    }
}

/// What a block waits for the user for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MotionWait {
    Pause,
}

/// What a block makes the machine do between moves.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MotionStop {
    /// queue empties before the block's moves
    pub drain: bool,
    /// s standing still after the drain
    pub dwell: f64,
    /// waits for the user (tool waits come from routine moves)
    pub wait: Option<MotionWait>,
    /// spindle state after it (M3/M4 → true, M5 → false)
    pub spindle: Option<bool>,
}

/// How a kind of machine moves: its limits, and the blocks that stop it between moves.
#[derive(Debug, Clone)]
pub struct MotionModel {
    pub defaults: MachineLimits,
    /// The limits a machine's configuration sets, from its text and revision; the defaults
    /// without.
    pub limits: fn(configuration: Option<&str>, revision: Option<&str>) -> MachineLimits,
    /// What a block makes the machine do between moves; None for a block that does not stop it.
    pub stop: fn(words: &[NcWordLike], spindle_on: bool, limits: &MachineLimits) -> Option<MotionStop>,
}
