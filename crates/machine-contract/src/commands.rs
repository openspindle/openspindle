//! The machine's closed command set. A line typed in the console is its own
//! request, admitted like these and held to the machine's program rules, and Stop is its own
//! procedure.

use openspindle_nc::numbers::grouped;
use serde::{Deserialize, Serialize};

use crate::primitives::is_uuid;
use crate::telemetry::Axis;
use crate::{Invalid, check};

/// The ranges a machine's manual controls accept, which its firmware adapter declares:
/// application limits, not a claim about the machine's maximum rating. Commands are held to the
/// connected machine's limits when they are admitted (`outside_limits`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ControlLimits {
    pub jog_min_distance: f64,
    pub jog_max_distance: f64,
    /// Jog speeds are shares of the machine's maximum.
    pub jog_min_speed_scale: f64,
    pub jog_max_speed_scale: f64,
    pub spindle_rpm_min: f64,
    pub spindle_rpm_max: f64,
    /// Feed and spindle overrides, in percent.
    pub override_min: f64,
    pub override_max: f64,
    /// Where the machine may move in machine coordinates: its soft limits. None when the
    /// adapter declares none; a move to a position is then refused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub travel: Option<MachineTravel>,
}

/// A machine's soft limits in machine coordinates, X, Y and Z, mm: its firmware stops a move
/// that would leave them.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MachineTravel {
    pub min: [f64; 3],
    pub max: [f64; 3],
}

/// How far inside a machine's soft limits a move to a position must end, mm.
pub const TRAVEL_MARGIN: f64 = 10.0;

impl MachineTravel {
    /// Whether `value` on the axis `index` (X 0, Y 1, Z 2) lies `TRAVEL_MARGIN` inside the
    /// soft limits.
    pub fn holds(&self, index: usize, value: f64) -> bool {
        match (self.min.get(index), self.max.get(index)) {
            (Some(min), Some(max)) => value >= min + TRAVEL_MARGIN && value <= max - TRAVEL_MARGIN,
            _ => false,
        }
    }
}

/// Where a go-to move ends in X and Y.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GoToTarget {
    Clearance,
    Origin,
    #[serde(rename = "anchor1")]
    Anchor1,
    #[serde(rename = "anchor2")]
    Anchor2,
}

/// A command the controller takes, tagged by `type` as the union is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
pub enum MachineCommand {
    Jog {
        axis: Axis,
        distance: f64,
        speed_scale: f64,
    },
    Home,
    Unlock,
    Zero {
        axes: Vec<Axis>,
    },
    /// Sets where the tool is to `position` in work coordinates on `axis`, mm: zeroing is the
    /// same at 0. Z also takes the tool now in the spindle as the one later lengths are from.
    TouchOff {
        axis: Axis,
        position: f64,
    },
    /// Keeps work X0 Y0 of the active work coordinate system (normally G54) at machine `x` and
    /// `y`, mm, wherever the tool is. Work Z0 at machine `z` when given; else work Z stays as it
    /// is.
    SetWorkOffset {
        x: f64,
        y: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        z: Option<f64>,
    },
    /// Up to the clearance height, then over to `target` in X and Y.
    GoTo {
        target: GoToTarget,
    },
    /// Up to the clearance height, then over to machine `x` and `y`, then down to machine `z`
    /// when given, mm: at rapid, or with `approach` its last part at a feed. Refused outside the
    /// machine's travel: every value must lie 10 mm (`TRAVEL_MARGIN`) inside the soft limits its
    /// adapter declares (`ControlLimits::travel`), never beyond them.
    MoveTo {
        x: f64,
        y: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        z: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        approach: Option<MoveApproach>,
    },
    SpindleStart {
        rpm: f64,
    },
    SpindleStop,
    Light {
        enabled: bool,
    },
    LightOffWhenIdle {
        connection_id: String,
    },
    Beep {
        enabled: bool,
    },
    Vacuum {
        enabled: bool,
    },
    VacuumAuto {
        enabled: bool,
    },
    FeedOverride {
        percent: f64,
    },
    SpindleOverride {
        percent: f64,
    },
    Pause,
    Resume,
    ConfirmToolChange,
    /// Stops applying the height map the machine probed last.
    ClearHeightMap,
    /// Tells the machine which tool its spindle holds, -1 for none, without changing or
    /// measuring it: its tool offset stays.
    SetTool {
        tool: f64,
    },
    /// The machine's own tool change to `tool`: it waits for the tool to be installed
    /// (`ConfirmToolChange`), then measures it. A change to the tool it holds changes nothing.
    ChangeTool {
        tool: f64,
    },
    /// One probe touch, machine coordinates in mm: straight to `from`, then a probing move
    /// towards `to` at `feed` mm/min that stops at the first contact, then straight back to
    /// `from`. Where it touched comes back with it (`ProbeContact`); it sets no work offset. Refused
    /// outside the machine's travel as `MoveTo` is: `from` and `to` must lie 10 mm
    /// (`TRAVEL_MARGIN`) inside the soft limits.
    ProbeTouch {
        from: [f64; 3],
        to: [f64; 3],
        feed: f64,
    },
}

/// What a probe touch (`MachineCommand::ProbeTouch`) reports: where the probe stopped, machine
/// coordinates in mm, and whether it touched there or searched to the end without a contact.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProbeContact {
    pub machine: [f64; 3],
    pub touched: bool,
}

/// The fastest feed a probe touch takes, mm/min.
pub const PROBE_TOUCH_MAX_FEED: f64 = 5000.0;

/// The end of a move's way down at a feed instead of at rapid (`MachineCommand::MoveTo`): the
/// last `distance` mm down to its Z at `feed` mm/min, as a probe comes down beside a side it is
/// to touch.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MoveApproach {
    pub distance: f64,
    pub feed: f64,
}

/// A command's kind: its `type`, which availability is keyed by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CommandKind {
    Jog,
    Home,
    Unlock,
    Zero,
    TouchOff,
    SetWorkOffset,
    GoTo,
    MoveTo,
    SpindleStart,
    SpindleStop,
    Light,
    LightOffWhenIdle,
    Beep,
    Vacuum,
    VacuumAuto,
    FeedOverride,
    SpindleOverride,
    Pause,
    Resume,
    ConfirmToolChange,
    ClearHeightMap,
    SetTool,
    ChangeTool,
    ProbeTouch,
}

impl CommandKind {
    pub const ALL: [Self; 24] = [
        Self::Jog,
        Self::Home,
        Self::Unlock,
        Self::Zero,
        Self::TouchOff,
        Self::SetWorkOffset,
        Self::GoTo,
        Self::MoveTo,
        Self::SpindleStart,
        Self::SpindleStop,
        Self::Light,
        Self::LightOffWhenIdle,
        Self::Beep,
        Self::Vacuum,
        Self::VacuumAuto,
        Self::FeedOverride,
        Self::SpindleOverride,
        Self::Pause,
        Self::Resume,
        Self::ConfirmToolChange,
        Self::ClearHeightMap,
        Self::SetTool,
        Self::ChangeTool,
        Self::ProbeTouch,
    ];

    /// Admitted while a program streams; verified by telemetry only, never by acknowledgements.
    pub fn is_job_concurrent(self) -> bool {
        matches!(
            self,
            Self::Light
                | Self::Beep
                | Self::FeedOverride
                | Self::SpindleOverride
                | Self::Pause
                | Self::Resume
                | Self::ConfirmToolChange
        )
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Jog => "Jog",
            Self::Home => "Home",
            Self::Unlock => "Unlock",
            Self::Zero => "Zero",
            Self::TouchOff => "Touch off",
            Self::SetWorkOffset => "Set work offset",
            Self::GoTo => "Go to",
            Self::MoveTo => "Move to",
            Self::SpindleStart => "Start spindle",
            Self::SpindleStop => "Stop spindle",
            Self::Light => "Work light",
            Self::LightOffWhenIdle => "Automatic work light off",
            Self::Beep => "Beep",
            Self::Vacuum => "Vacuum",
            Self::VacuumAuto => "Vacuum follows spindle",
            Self::FeedOverride => "Feed override",
            Self::SpindleOverride => "Spindle override",
            Self::Pause => "Pause",
            Self::Resume => "Resume",
            Self::ConfirmToolChange => "Tool installed",
            Self::ClearHeightMap => "Clear height map",
            Self::SetTool => "Set tool",
            Self::ChangeTool => "Change tool",
            Self::ProbeTouch => "Probe touch",
        }
    }
}

fn is_int(value: f64) -> bool {
    value.is_finite() && value.fract() == 0.0
}

fn coordinate(value: f64) -> Result<(), Invalid> {
    check(value.is_finite() && (-10_000.0..=10_000.0).contains(&value), "Enter a position within ±10,000 mm.")
}

impl MachineCommand {
    pub fn kind(&self) -> CommandKind {
        match self {
            Self::Jog { .. } => CommandKind::Jog,
            Self::Home => CommandKind::Home,
            Self::Unlock => CommandKind::Unlock,
            Self::Zero { .. } => CommandKind::Zero,
            Self::TouchOff { .. } => CommandKind::TouchOff,
            Self::SetWorkOffset { .. } => CommandKind::SetWorkOffset,
            Self::GoTo { .. } => CommandKind::GoTo,
            Self::MoveTo { .. } => CommandKind::MoveTo,
            Self::SpindleStart { .. } => CommandKind::SpindleStart,
            Self::SpindleStop => CommandKind::SpindleStop,
            Self::Light { .. } => CommandKind::Light,
            Self::LightOffWhenIdle { .. } => CommandKind::LightOffWhenIdle,
            Self::Beep { .. } => CommandKind::Beep,
            Self::Vacuum { .. } => CommandKind::Vacuum,
            Self::VacuumAuto { .. } => CommandKind::VacuumAuto,
            Self::FeedOverride { .. } => CommandKind::FeedOverride,
            Self::SpindleOverride { .. } => CommandKind::SpindleOverride,
            Self::Pause => CommandKind::Pause,
            Self::Resume => CommandKind::Resume,
            Self::ConfirmToolChange => CommandKind::ConfirmToolChange,
            Self::ClearHeightMap => CommandKind::ClearHeightMap,
            Self::SetTool { .. } => CommandKind::SetTool,
            Self::ChangeTool { .. } => CommandKind::ChangeTool,
            Self::ProbeTouch { .. } => CommandKind::ProbeTouch,
        }
    }

    /// `MachineCommandSchema`'s checks on the command's values.
    pub fn validate(&self) -> Result<(), Invalid> {
        match self {
            Self::Jog { distance, speed_scale, .. } => {
                check(distance.is_finite() && *distance != 0.0, "Jog distance must not be 0.")?;
                check(speed_scale.is_finite() && *speed_scale > 0.0, "Jog speed must be positive.")?;
                check(*speed_scale <= 1.0, "Jog speed is a share of the maximum, at most 1.")
            }
            Self::Zero { axes } => {
                check(!axes.is_empty() && axes.len() <= 3, "Choose the axes to zero.")?;
                let mut unique = axes.clone();
                unique.sort();
                unique.dedup();
                check(unique.len() == axes.len(), "Choose unique axes to zero.")
            }
            Self::TouchOff { position, .. } => coordinate(*position),
            Self::SetWorkOffset { x, y, z } => {
                coordinate(*x).and_then(|()| coordinate(*y)).and_then(|()| z.map_or(Ok(()), coordinate))
            }
            Self::MoveTo { x, y, z, approach } => {
                check(
                    x.is_finite() && y.is_finite() && z.is_none_or(f64::is_finite),
                    "The position must be a number.",
                )?;
                let Some(approach) = approach else { return Ok(()) };
                check(z.is_some(), "A move down at a feed needs the Z it goes down to.")?;
                check(
                    approach.distance.is_finite() && approach.distance >= 0.0,
                    "A move's way down at a feed must be a length of 0 or more.",
                )?;
                check(
                    approach.feed.is_finite() && approach.feed > 0.0 && approach.feed <= PROBE_TOUCH_MAX_FEED,
                    "A move's feed down must be above 0, at most 5000 mm/min.",
                )
            }
            Self::ProbeTouch { from, to, feed } => {
                check(
                    from.iter().chain(to).all(|value| value.is_finite()),
                    "The position must be a number.",
                )?;
                let distance = (0..3).map(|axis| (to[axis] - from[axis]).powi(2)).sum::<f64>().sqrt();
                check(distance >= 0.01, "A probe touch must search at least 0.01 mm.")?;
                check(
                    feed.is_finite() && *feed > 0.0 && *feed <= PROBE_TOUCH_MAX_FEED,
                    "A probe touch's feed must be above 0, at most 5000 mm/min.",
                )
            }
            Self::SpindleStart { rpm } => {
                check(is_int(*rpm) && *rpm > 0.0, "Spindle target must be a whole number of RPM.")
            }
            Self::LightOffWhenIdle { connection_id } => {
                check(is_uuid(connection_id), "Expected a connection id.")
            }
            Self::FeedOverride { percent } | Self::SpindleOverride { percent } => {
                check(is_int(*percent) && *percent > 0.0, "Override must be a whole percentage.")
            }
            Self::SetTool { tool } => {
                check(is_int(*tool) && (-1.0..=999_999.0).contains(tool), "Choose a tool from -1 to 999999.")
            }
            Self::ChangeTool { tool } => {
                check(is_int(*tool) && (0.0..=999_999.0).contains(tool), "Choose a tool from 0 to 999999.")
            }
            _ => Ok(()),
        }
    }
}

/// A share as a percentage, to at most 6 decimals.
fn percent(share: f64) -> String {
    let value = (share * 100.0 * 1e6).round() / 1e6;
    format!("{value}")
}

/// A number rounded to a whole one, its thousands separated by commas; a negative one keeps its
/// sign where it rounds to zero.
fn grouped_whole(value: f64) -> String {
    let sign = if value < 0.0 { "-" } else { "" };
    format!("{sign}{}", grouped(value.abs().round() as u64))
}

/// Why a command's values fall outside a machine's control limits; None when they are within.
pub fn outside_limits(command: &MachineCommand, limits: &ControlLimits) -> Option<String> {
    match command {
        MachineCommand::Jog { distance, speed_scale, .. } => {
            let distance = distance.abs();
            if distance < limits.jog_min_distance || distance > limits.jog_max_distance {
                return Some(format!(
                    "Jog distance must be {}–{} mm.",
                    limits.jog_min_distance, limits.jog_max_distance
                ));
            }
            if *speed_scale < limits.jog_min_speed_scale || *speed_scale > limits.jog_max_speed_scale {
                return Some(format!(
                    "Jog speed must be {}–{}%.",
                    percent(limits.jog_min_speed_scale),
                    percent(limits.jog_max_speed_scale)
                ));
            }
            None
        }
        MachineCommand::SpindleStart { rpm } => {
            (*rpm < limits.spindle_rpm_min || *rpm > limits.spindle_rpm_max).then(|| {
                format!(
                    "Spindle target must be an integer from {} to {} RPM.",
                    grouped_whole(limits.spindle_rpm_min),
                    grouped_whole(limits.spindle_rpm_max)
                )
            })
        }
        MachineCommand::FeedOverride { percent } | MachineCommand::SpindleOverride { percent } => {
            (*percent < limits.override_min || *percent > limits.override_max).then(|| {
                format!(
                    "Override must be an integer from {} to {} percent.",
                    limits.override_min, limits.override_max
                )
            })
        }
        MachineCommand::MoveTo { x, y, z, .. } => {
            // Fails closed: a machine that declares no travel takes no move to a position.
            let Some(travel) = limits.travel else {
                return Some("This machine doesn't report its travel.".to_owned());
            };
            let within = travel.holds(0, *x) && travel.holds(1, *y) && z.is_none_or(|z| travel.holds(2, z));
            (!within).then(|| "Outside the machine's travel.".to_owned())
        }
        MachineCommand::ProbeTouch { from, to, .. } => {
            let Some(travel) = limits.travel else {
                return Some("This machine doesn't report its travel.".to_owned());
            };
            let within = (0..3).all(|axis| travel.holds(axis, from[axis]) && travel.holds(axis, to[axis]));
            (!within).then(|| "Outside the machine's travel.".to_owned())
        }
        _ => None,
    }
}
