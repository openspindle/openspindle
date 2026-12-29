//! The machine's state as its firmware reports it. Missing reports stay None
//! and are never estimated.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MachineState {
    Idle,
    Run,
    Home,
    Hold,
    Pause,
    Wait,
    Tool,
    Alarm,
    Sleep,
}

impl MachineState {
    pub const ALL: [Self; 9] = [
        Self::Idle,
        Self::Run,
        Self::Home,
        Self::Hold,
        Self::Pause,
        Self::Wait,
        Self::Tool,
        Self::Alarm,
        Self::Sleep,
    ];

    /// The state's name as the firmware and the contract write it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Idle => "Idle",
            Self::Run => "Run",
            Self::Home => "Home",
            Self::Hold => "Hold",
            Self::Pause => "Pause",
            Self::Wait => "Wait",
            Self::Tool => "Tool",
            Self::Alarm => "Alarm",
            Self::Sleep => "Sleep",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Axis {
    X,
    Y,
    Z,
}

impl Axis {
    pub const ALL: [Self; 3] = [Self::X, Self::Y, Self::Z];

    /// The axis's place in an `[x, y, z]` array.
    pub fn index(self) -> usize {
        match self {
            Self::X => 0,
            Self::Y => 1,
            Self::Z => 2,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::X => "X",
            Self::Y => "Y",
            Self::Z => "Z",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Position {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub a: Option<f64>,
    pub b: Option<f64>,
}

impl Position {
    pub const fn xyz(x: f64, y: f64, z: f64) -> Self {
        Self { x, y, z, a: None, b: None }
    }

    pub fn axis(&self, axis: Axis) -> f64 {
        match axis {
            Axis::X => self.x,
            Axis::Y => self.y,
            Axis::Z => self.z,
        }
    }
}

/// Player progress as the firmware reports it; the percentage is rounded by the firmware.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JobProgress {
    pub line: u64,
    pub percent: f64,
    pub elapsed_seconds: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Units {
    Mm,
    In,
}

/// Firmware-reported machine state. Missing reports stay None and are never estimated.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Telemetry {
    pub received_at: f64,
    pub state: MachineState,
    pub units: Units,
    pub absolute: bool,
    pub machine: Option<Position>,
    pub work: Option<Position>,
    /// Where work offset is in machine coordinates, as the machine keeps it: the active work
    /// coordinate system's offset (with any G92 shift), from the machine and work positions and
    /// the tool offset. None while any of them is unknown.
    pub work_origin: Option<Position>,
    pub feed: Option<f64>,
    pub requested_feed: Option<f64>,
    pub feed_override: Option<f64>,
    pub spindle_rpm: Option<f64>,
    pub spindle_target_rpm: Option<f64>,
    pub spindle_override: Option<f64>,
    pub spindle_temperature: Option<f64>,
    pub controller_temperature: Option<f64>,
    pub spindle_on: Option<bool>,
    pub tool: Option<f64>,
    /// The tool's length offset from the tool work Z was set with, in millimetres.
    pub tool_offset: Option<f64>,
    /// The tool a manual tool change is waiting for.
    pub requested_tool: Option<f64>,
    pub laser_mode: Option<bool>,
    pub vacuum_auto: Option<bool>,
    pub blowing_auto: Option<bool>,
    pub bed_clean_auto: Option<bool>,
    pub anti_static: Option<bool>,
    pub light_on: Option<bool>,
    pub beep_on: Option<bool>,
    /// The external extractor output; not the controller's power fan.
    pub vacuum_on: Option<bool>,
    pub vacuum_power: Option<f64>,
    /// The spindle air (the spindle fan, which blowing turns on with the spindle) and its power.
    pub spindle_air_on: Option<bool>,
    pub spindle_air_power: Option<f64>,
    pub job: Option<JobProgress>,
    /// Halt reason while the controller is halted.
    pub alarm: Option<f64>,
    pub estop: Option<bool>,
    /// Maximum height-map deviation while compensation is active.
    pub compensation: Option<f64>,
}

impl Telemetry {
    /// A report with only what every status line says; the rest unknown.
    pub fn new(received_at: f64, state: MachineState) -> Self {
        Self {
            received_at,
            state,
            units: Units::Mm,
            absolute: true,
            machine: None,
            work: None,
            work_origin: None,
            feed: None,
            requested_feed: None,
            feed_override: None,
            spindle_rpm: None,
            spindle_target_rpm: None,
            spindle_override: None,
            spindle_temperature: None,
            controller_temperature: None,
            spindle_on: None,
            tool: None,
            tool_offset: None,
            requested_tool: None,
            laser_mode: None,
            vacuum_auto: None,
            blowing_auto: None,
            bed_clean_auto: None,
            anti_static: None,
            light_on: None,
            beep_on: None,
            vacuum_on: None,
            vacuum_power: None,
            spindle_air_on: None,
            spindle_air_power: None,
            job: None,
            alarm: None,
            estop: None,
            compensation: None,
        }
    }
}

/// Status older than this is not trusted for any decision.
pub const TELEMETRY_FRESH_MS: f64 = 5000.0;

/// A whole-number reading (a tool, an alarm code) the contract keeps as f64: rounded, and clamped
/// to `i32`.
fn whole(value: f64) -> i32 {
    // `as` saturates, and NaN becomes 0.
    value.round() as i32
}

impl Telemetry {
    /// The tool in the spindle as a whole number; -1 for none.
    pub fn tool_number(&self) -> Option<i32> {
        self.tool.map(whole)
    }

    /// The tool a manual tool change is waiting for, as a whole number.
    pub fn requested_tool_number(&self) -> Option<i32> {
        self.requested_tool.map(whole)
    }

    /// The halt reason as a whole number.
    pub fn alarm_code(&self) -> Option<i32> {
        self.alarm.map(whole)
    }

    /// Whether it is recent enough to decide on at `now`: received within the last few seconds,
    /// and not from the future.
    pub fn is_fresh(&self, now: f64) -> bool {
        now - self.received_at <= TELEMETRY_FRESH_MS && self.received_at <= now + 1000.0
    }
}

/// Fresh telemetry: received within the last few seconds, and not from the future.
pub fn is_fresh(telemetry: Option<&Telemetry>, now: f64) -> bool {
    telemetry.is_some_and(|telemetry| telemetry.is_fresh(now))
}
