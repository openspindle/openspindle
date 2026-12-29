//! Makera commands on the wire, what proves each took effect, and the machine states the
//! firmware takes them in.

use std::sync::{Mutex, PoisonError};

use openspindle_machine_contract::command_rules::{FirmwareRules, Identity};
use openspindle_machine_contract::commands::{CommandKind, GoToTarget, MachineCommand, ProbeContact};
use openspindle_machine_contract::job::{JobState, WaitReason};
use openspindle_machine_contract::telemetry::{MachineState, Telemetry, Units};
use openspindle_nc::numbers::{decimal_4, number_text};

use super::codec::frame_types;
use crate::firmware::adapter::{CommandPlan, OutboundFrame};

const MM_PER_INCH: f64 = 25.4;

/// How a command goes on the wire besides its payload and proof.
struct PlanOptions {
    acknowledged: bool,
    timeout_ms: u64,
    motion: bool,
    starts_from_alarm: bool,
}

impl Default for PlanOptions {
    fn default() -> Self {
        Self { acknowledged: true, timeout_ms: 8000, motion: false, starts_from_alarm: false }
    }
}

fn command(
    payload: impl Into<String>,
    verify: impl Fn(&Telemetry, &Telemetry) -> bool + Send + Sync + 'static,
    options: PlanOptions,
) -> CommandPlan {
    CommandPlan {
        frame: OutboundFrame::text(frame_types::COMMAND, payload),
        then: Vec::new(),
        acknowledged: options.acknowledged,
        timeout_ms: options.timeout_ms,
        motion: options.motion,
        starts_from_alarm: options.starts_from_alarm,
        verify: Box::new(verify),
    }
}

/// ATCHandler's go-to codes: each lifts Z to the clearance height first.
fn go_to_code(target: GoToTarget) -> &'static str {
    match target {
        GoToTarget::Clearance => "M496.1",
        GoToTarget::Origin => "M496.2",
        GoToTarget::Anchor1 => "M496.3",
        GoToTarget::Anchor2 => "M496.4",
    }
}

/// How long a go-to that moved nothing stays Idle before it counts as there already, ms.
const GO_TO_SETTLE_MS: f64 = 1500.0;

/// What a go-to has seen so far: whether the machine moved, and since when it is watched.
struct GoToProgress {
    moved: bool,
    since: Option<f64>,
}

/// Whether a go-to has ended. ATCHandler moves in its main loop after the ok, so Idle alone does
/// not tell: the machine must have moved since, or stayed put long enough to have been there
/// already. Work X0 Y0 is also checked by position; the clearance position and the anchors are
/// the machine's own settings, which telemetry does not report.
fn arrived(target: GoToTarget) -> impl Fn(&Telemetry, &Telemetry) -> bool + Send + Sync + 'static {
    let progress = Mutex::new(GoToProgress { moved: false, since: None });
    move |after: &Telemetry, before: &Telemetry| {
        let mut progress = progress.lock().unwrap_or_else(PoisonError::into_inner);
        let since = *progress.since.get_or_insert(after.received_at);
        let shifted = match (before.machine, after.machine) {
            (Some(from), Some(to)) => {
                (to.x - from.x).abs() > 0.001
                    || (to.y - from.y).abs() > 0.001
                    || (to.z - from.z).abs() > 0.001
            }
            _ => false,
        };
        if after.state != MachineState::Idle || shifted {
            progress.moved = true;
        }
        if after.state != MachineState::Idle {
            return false;
        }
        if target == GoToTarget::Origin
            && !after.work.is_some_and(|work| work.x.abs() < 0.005 && work.y.abs() < 0.005)
        {
            return false;
        }
        progress.moved || after.received_at - since >= GO_TO_SETTLE_MS
    }
}

/// Where a move to a position rises to first: the Z1 machine definition's clearance retract (`G53 G0 Z-3`),
/// the clearance Makera sets (`coordinate.clearance_z`), which compiled programs and probing
/// travel rise to as well.
const CLEARANCE_Z: f64 = -3.0;

/// How close to the position asked a move to it ends, mm.
const MOVE_TO_TOLERANCE: f64 = 0.005;

/// Whether a move to machine `x` and `y` (and `z`) has ended: Idle there, once the machine has
/// moved since it was sent. A status from before its lines took effect shows the machine Idle
/// where it was, so being there counts only when nothing had to move: already at `x` and `y` at
/// the clearance height, with no `z` below it.
fn moved_to(
    x: f64,
    y: f64,
    z: Option<f64>,
) -> impl Fn(&Telemetry, &Telemetry) -> bool + Send + Sync + 'static {
    let moved = Mutex::new(false);
    move |after: &Telemetry, before: &Telemetry| {
        let mut moved = moved.lock().unwrap_or_else(PoisonError::into_inner);
        let (Some(from), Some(to)) = (before.machine, after.machine) else { return false };
        let shifted =
            (to.x - from.x).abs() > 0.001 || (to.y - from.y).abs() > 0.001 || (to.z - from.z).abs() > 0.001;
        if after.state != MachineState::Idle || shifted {
            *moved = true;
        }
        let at = |value: f64, target: f64| (value - target).abs() <= MOVE_TO_TOLERANCE;
        if after.state != MachineState::Idle || !at(to.x, x) || !at(to.y, y) || !z.is_none_or(|z| at(to.z, z))
        {
            return false;
        }
        let still =
            at(from.x, x) && at(from.y, y) && at(from.z, CLEARANCE_Z) && z.is_none_or(|z| at(z, CLEARANCE_Z));
        *moved || still
    }
}

/// How close to where it started a probe touch ends, back there after its contact, mm.
const TOUCH_RETURN_TOLERANCE: f64 = 0.01;

/// Whether a probe touch has ended: Idle back at `from`.
fn touched_back(from: [f64; 3]) -> impl Fn(&Telemetry, &Telemetry) -> bool + Send + Sync + 'static {
    move |after: &Telemetry, _: &Telemetry| {
        let Some(at) = after.machine else { return false };
        after.state == MachineState::Idle
            && [at.x, at.y, at.z]
                .iter()
                .zip(from)
                .all(|(value, target)| (value - target).abs() <= TOUCH_RETURN_TOLERANCE)
    }
}

/// How long a probe touch may take: its search at its feed, both straight moves at a slow
/// rapid, and a margin for the replies, ms.
fn touch_timeout(from: [f64; 3], to: [f64; 3], feed: f64, position: [f64; 3]) -> u64 {
    let length =
        |a: [f64; 3], b: [f64; 3]| (0..3).map(|axis| (b[axis] - a[axis]).powi(2)).sum::<f64>().sqrt();
    let search = length(from, to) / feed.max(1.0) * 60_000.0;
    let moves = (length(position, from) + length(from, to)) / 500.0 * 60_000.0;
    (search * 1.5 + moves + 15_000.0).min(600_000.0) as u64
}

/// ZProbe's report of a probing move (`G38.n`): `[PRB:x,y,z:n]`, where it stopped in machine
/// coordinates (the controller's units) and 1 when the probe touched there, 0 when it searched
/// to the end without a contact. None for other text.
pub fn probe_contact(text: &str) -> Option<ProbeContact> {
    let inner = text.trim().strip_prefix("[PRB:")?.strip_suffix(']')?;
    let (position, flag) = inner.rsplit_once(':')?;
    let touched = match flag {
        "1" => true,
        "0" => false,
        _ => return None,
    };
    let mut values =
        position.split(',').map(|value| value.trim().parse::<f64>().ok().filter(|v| v.is_finite()));
    let machine = [values.next()??, values.next()??, values.next()??];
    if values.next().is_some() {
        return None;
    }
    Some(ProbeContact { machine, touched })
}

/// SimpleShell, Robot, Player, SpindleControl and Switch handlers, each with its telemetry proof.
pub fn plan_makera_command(action: &MachineCommand, telemetry: &Telemetry) -> CommandPlan {
    let inch = telemetry.units == Units::In;
    match *action {
        MachineCommand::Jog { axis, distance, speed_scale } => {
            // $J distances follow the controller's unit mode; the UI works in millimetres.
            let sent = if inch { distance / MM_PER_INCH } else { distance };
            command(
                format!("$J {}{} F{}", axis.name(), decimal_4(sent), decimal_4(speed_scale)),
                move |after, before| match (before.machine, after.machine) {
                    (Some(start), Some(end)) => {
                        after.state == MachineState::Idle
                            && (end.axis(axis) - start.axis(axis) - distance).abs()
                                <= (distance.abs() * 0.4).min(0.005)
                    }
                    _ => false,
                },
                PlanOptions { acknowledged: false, timeout_ms: 30000, motion: true, ..Default::default() },
            )
        }
        MachineCommand::Home => command(
            "$H",
            |after, _| after.state == MachineState::Idle,
            PlanOptions { timeout_ms: 80000, motion: true, starts_from_alarm: true, ..Default::default() },
        ),
        // Clears the halt ("[Caution: Unlocked]"); a controller that is not halted says nothing.
        MachineCommand::Unlock => command(
            "$X",
            |after, _| after.state != MachineState::Alarm,
            PlanOptions { starts_from_alarm: true, ..Default::default() },
        ),
        MachineCommand::Zero { ref axes } => {
            let words: Vec<String> = axes.iter().map(|axis| format!("{}0", axis.name())).collect();
            let axes = axes.clone();
            command(
                format!("G10 L20 P0 {}", words.join(" ")),
                move |after, _| {
                    after.work.is_some_and(|work| axes.iter().all(|axis| work.axis(*axis).abs() < 0.001))
                },
                PlanOptions::default(),
            )
        }
        MachineCommand::TouchOff { axis, position } => {
            // G10 L20 takes the controller's unit mode; the UI works in millimetres.
            let sent = if inch { position / MM_PER_INCH } else { position };
            command(
                format!("G10 L20 P0 {}{}", axis.name(), decimal_4(sent)),
                move |after, _| after.work.is_some_and(|work| (work.axis(axis) - position).abs() < 0.001),
                PlanOptions::default(),
            )
        }
        MachineCommand::SetWorkOffset { x, y, z } => {
            // G10 L2 takes the controller's unit mode; P0 is the work coordinate system in use.
            let scale = if inch { 1.0 / MM_PER_INCH } else { 1.0 };
            let mut line = format!("G10 L2 P0 X{} Y{}", decimal_4(x * scale), decimal_4(y * scale));
            if let Some(z) = z {
                line.push_str(&format!(" Z{}", decimal_4(z * scale)));
            }
            command(
                line,
                move |after, _| {
                    after.work_origin.is_some_and(|origin| {
                        (origin.x - x).abs() < 0.001
                            && (origin.y - y).abs() < 0.001
                            && z.is_none_or(|z| (origin.z - z).abs() < 0.001)
                    })
                },
                PlanOptions::default(),
            )
        }
        MachineCommand::GoTo { target } => command(
            go_to_code(target),
            arrived(target),
            PlanOptions { timeout_ms: 60000, motion: true, ..Default::default() },
        ),
        // G53 takes the controller's unit mode; the UI works in millimetres. A G53 line moves
        // once (GcodeDispatch) and a command frame is one line, so each move is a line of its own.
        // With an approach, the last part of the way down is a G53 G1 at its feed (mm/min, which
        // the unit mode scales as it does the position).
        MachineCommand::MoveTo { x, y, z, approach } => {
            let scale = if inch { 1.0 / MM_PER_INCH } else { 1.0 };
            let fed = approach.zip(z).map(|(approach, z)| {
                let from = (z + approach.distance).min(CLEARANCE_Z);
                (from, approach.feed, (from - z).max(0.0))
            });
            // The feed's time on top of the rapid moves', twice over.
            let slow = fed.map_or(0, |(_, feed, distance)| (distance / feed * 60_000.0 * 2.0).ceil() as u64);
            let mut plan = command(
                format!("G53 G0 Z{}", decimal_4(CLEARANCE_Z * scale)),
                moved_to(x, y, z),
                PlanOptions { timeout_ms: 60000 + slow, motion: true, ..Default::default() },
            );
            let mut then = vec![format!("G53 G0 X{} Y{}", decimal_4(x * scale), decimal_4(y * scale))];
            match (z, fed) {
                (Some(z), Some((from, feed, _))) => then.extend([
                    format!("G53 G0 Z{}", decimal_4(from * scale)),
                    format!("G53 G1 Z{} F{}", decimal_4(z * scale), decimal_4(feed * scale)),
                ]),
                (Some(z), None) => then.push(format!("G53 G0 Z{}", decimal_4(z * scale))),
                (None, _) => {}
            }
            plan.then =
                then.into_iter().map(|line| OutboundFrame::text(frame_types::COMMAND, line)).collect();
            plan
        }
        // ZProbe's G38: its X, Y and Z are always a distance from where the probe is, in mm
        // whatever the unit mode (rules refuse inches), and it waits for queued moves first. G38.3
        // reports a search that ends without a contact ([PRB:…:0]) instead of halting, as G38.2
        // would. The straight moves are G53 lines of their own (GcodeDispatch moves once per G53
        // line), so nothing switches the controller to relative moves.
        MachineCommand::ProbeTouch { from, to, feed } => {
            let point = |at: [f64; 3]| {
                format!("G53 G0 X{} Y{} Z{}", decimal_4(at[0]), decimal_4(at[1]), decimal_4(at[2]))
            };
            let mut search = String::from("G38.3");
            for (axis, name) in ["X", "Y", "Z"].iter().enumerate() {
                let distance = to[axis] - from[axis];
                if distance.abs() >= 0.0005 {
                    search.push_str(&format!(" {name}{}", decimal_4(distance)));
                }
            }
            search.push_str(&format!(" F{}", decimal_4(feed)));
            let position = telemetry.machine.map_or(from, |at| [at.x, at.y, at.z]);
            let mut plan = command(
                point(from),
                touched_back(from),
                PlanOptions {
                    timeout_ms: touch_timeout(from, to, feed, position),
                    motion: true,
                    ..Default::default()
                },
            );
            plan.then = [search, point(from)]
                .into_iter()
                .map(|line| OutboundFrame::text(frame_types::COMMAND, line))
                .collect();
            plan
        }
        MachineCommand::SpindleStart { rpm } => command(
            format!("M3 S{}", number_text(rpm)),
            move |after, _| after.spindle_on == Some(true) && after.spindle_target_rpm == Some(rpm),
            PlanOptions { motion: true, ..Default::default() },
        ),
        MachineCommand::SpindleStop => command(
            "M5",
            |after, _| after.spindle_on == Some(false),
            PlanOptions { motion: true, ..Default::default() },
        ),
        MachineCommand::Light { enabled } => command(
            if enabled { "M821" } else { "M822" },
            move |after, _| after.light_on == Some(enabled),
            PlanOptions::default(),
        ),
        MachineCommand::LightOffWhenIdle { .. } => {
            command("M822", |after, _| after.light_on == Some(false), PlanOptions::default())
        }
        MachineCommand::Beep { enabled } => command(
            if enabled { "M861" } else { "M862" },
            move |after, _| after.beep_on == Some(enabled),
            PlanOptions::default(),
        ),
        MachineCommand::Vacuum { enabled } => command(
            if enabled { "M851 S100" } else { "M852" },
            move |after, _| after.vacuum_on == Some(enabled),
            PlanOptions::default(),
        ),
        MachineCommand::VacuumAuto { enabled } => command(
            if enabled { "M331" } else { "M332" },
            move |after, _| after.vacuum_auto == Some(enabled),
            PlanOptions::default(),
        ),
        MachineCommand::FeedOverride { percent } => command(
            format!("M220 S{}", number_text(percent)),
            move |after, _| after.feed_override == Some(percent),
            PlanOptions::default(),
        ),
        MachineCommand::SpindleOverride { percent } => command(
            format!("M223 S{}", number_text(percent)),
            move |after, _| after.spindle_override == Some(percent),
            PlanOptions::default(),
        ),
        // Suspend first finishes queued motion (up to 32 blocks) and any spindle dwell.
        MachineCommand::Pause => command(
            "suspend",
            |after, _| after.state == MachineState::Pause,
            PlanOptions { acknowledged: false, timeout_ms: 80000, ..Default::default() },
        ),
        MachineCommand::Resume => command(
            "resume",
            |after, _| matches!(after.state, MachineState::Run | MachineState::Idle),
            PlanOptions { acknowledged: false, ..Default::default() },
        ),
        MachineCommand::ConfirmToolChange => command(
            "M490.2",
            |after, _| matches!(after.state, MachineState::Idle | MachineState::Run | MachineState::Home),
            PlanOptions { acknowledged: false, ..Default::default() },
        ),
        // CartGridStrategy: the grid is cleared and compensation off, so the status drops its O.
        MachineCommand::ClearHeightMap => {
            command("M370", |after, _| after.compensation.is_none(), PlanOptions::default())
        }
        // ATCHandler: sets the active tool (kept in EEPROM), which T reports; nothing moves.
        MachineCommand::SetTool { tool } => command(
            format!("M493.2 T{}", number_text(tool)),
            move |after, _| after.tool == Some(tool),
            PlanOptions::default(),
        ),
        // ATCHandler's manual change: over to where it waits for the tool, which Tool reports.
        MachineCommand::ChangeTool { tool } => command(
            format!("M6 T{}", number_text(tool)),
            |after, _| after.state == MachineState::Tool,
            PlanOptions { acknowledged: false, timeout_ms: 60000, motion: true, ..Default::default() },
        ),
    }
}

fn valid_tool(tool: Option<f64>) -> bool {
    tool.is_some_and(|tool| tool > 0.0 && tool < 1000.0)
}

fn spindle_stopped(telemetry: &Telemetry) -> bool {
    telemetry.spindle_on == Some(false) && telemetry.spindle_rpm.unwrap_or(0.0) == 0.0
}

/// `message`, as the reason a request is refused.
fn refuse(message: &str) -> Option<String> {
    Some(message.to_owned())
}

/// `message` unless `ok`.
fn unless(ok: bool, message: &str) -> Option<String> {
    (!ok).then(|| message.to_owned())
}

const ESTOP_PRESSED: &str = "Release the machine emergency stop first.";
const ESTOP_UNKNOWN: &str = "Waiting for the machine to report a released emergency stop.";
const SPINDLE_UNKNOWN: &str = "The machine must report the spindle stopped first.";
const NOT_IDLE: &str = "This control requires an idle machine.";

/// Machine-state preconditions; connection, freshness, busy and job-stream checks live in the core.
#[derive(Debug, Clone, Copy, Default)]
pub struct MakeraRules;

impl FirmwareRules for MakeraRules {
    fn supports(&self, kind: CommandKind, telemetry: &Telemetry, identity: &Identity) -> bool {
        match kind {
            CommandKind::Jog | CommandKind::GoTo | CommandKind::MoveTo | CommandKind::ProbeTouch => {
                telemetry.machine.is_some()
            }
            CommandKind::Zero | CommandKind::TouchOff => telemetry.work.is_some(),
            CommandKind::SetWorkOffset => telemetry.work_origin.is_some(),
            CommandKind::SpindleStart | CommandKind::SpindleStop => {
                telemetry.spindle_rpm.is_some() && telemetry.laser_mode != Some(true)
            }
            CommandKind::Light => telemetry.light_on.is_some(),
            CommandKind::LightOffWhenIdle => {
                telemetry.light_on.is_some()
                    && telemetry.spindle_on.is_some()
                    && telemetry.spindle_rpm.is_some()
            }
            CommandKind::Beep => telemetry.beep_on.is_some(),
            CommandKind::Vacuum => telemetry.vacuum_on.is_some(),
            CommandKind::VacuumAuto => telemetry.vacuum_auto.is_some(),
            CommandKind::FeedOverride => telemetry.feed_override.is_some(),
            CommandKind::SpindleOverride => {
                telemetry.spindle_override.is_some() && telemetry.laser_mode != Some(true)
            }
            // On ATC machines M490.2 loosens the tool instead of ending a manual change.
            CommandKind::ConfirmToolChange => !identity.atc,
            // A tool changer would take a tool set by hand to be in its spindle and on the rack,
            // and changes tools from its rack rather than waiting for one.
            CommandKind::SetTool | CommandKind::ChangeTool => !identity.atc && telemetry.tool.is_some(),
            CommandKind::Home
            | CommandKind::Unlock
            | CommandKind::Pause
            | CommandKind::Resume
            | CommandKind::ClearHeightMap => true,
        }
    }

    fn command(&self, command: &MachineCommand, telemetry: &Telemetry) -> Option<String> {
        let state = telemetry.state;
        let idle = state == MachineState::Idle;
        let no_job = telemetry.job.is_none();
        let estop_pressed = telemetry.estop == Some(true);
        let estop_released = telemetry.estop == Some(false);
        match command {
            MachineCommand::LightOffWhenIdle { .. } => {
                if !idle || !no_job {
                    return refuse(
                        "Automatic work light off requires an idle machine with no active program.",
                    );
                }
                if telemetry.spindle_on != Some(false) || telemetry.spindle_rpm != Some(0.0) {
                    return refuse("Automatic work light off requires the spindle to be stopped.");
                }
                unless(telemetry.light_on == Some(true), "The work light is already off.")
            }
            // A halted controller answers these M-codes with "error:Alarm lock".
            MachineCommand::Light { .. } | MachineCommand::Beep { .. } => {
                unless(state != MachineState::Alarm, "Clear the alarm before using this control.")
            }
            MachineCommand::FeedOverride { .. } | MachineCommand::SpindleOverride { .. } => {
                if estop_pressed {
                    return refuse(ESTOP_PRESSED);
                }
                unless(
                    matches!(state, MachineState::Idle | MachineState::Run | MachineState::Pause),
                    "Overrides require an idle, running or paused machine.",
                )
            }
            MachineCommand::Pause => {
                if estop_pressed {
                    return refuse(ESTOP_PRESSED);
                }
                unless(state == MachineState::Run && !no_job, "Pause requires a running program.")
            }
            MachineCommand::Resume => {
                if estop_pressed {
                    return refuse(ESTOP_PRESSED);
                }
                unless(state == MachineState::Pause, "Resume requires a paused program.")
            }
            MachineCommand::ConfirmToolChange => {
                if !estop_released {
                    return refuse(ESTOP_UNKNOWN);
                }
                if telemetry.spindle_on != Some(false) {
                    return refuse(SPINDLE_UNKNOWN);
                }
                unless(
                    state == MachineState::Tool && telemetry.spindle_rpm == Some(0.0),
                    "Tool confirmation requires a tool-change wait with the spindle stopped.",
                )
            }
            MachineCommand::SpindleStop => unless(
                idle || state == MachineState::Pause
                    || (state == MachineState::Run && no_job && telemetry.feed == Some(0.0)),
                "Use Stop to interrupt machine motion.",
            ),
            MachineCommand::SpindleStart { .. } => {
                if !estop_released {
                    return refuse(ESTOP_UNKNOWN);
                }
                if !valid_tool(telemetry.tool) {
                    return refuse("The machine must report a cutting tool before starting the spindle.");
                }
                // A running spindle without motion accepts a new target speed.
                if telemetry.spindle_on == Some(true) {
                    return unless(
                        state == MachineState::Run && no_job && telemetry.feed == Some(0.0),
                        "Change the speed while the spindle runs without motion.",
                    );
                }
                if telemetry.spindle_on != Some(false) {
                    return refuse("Waiting for the machine to report the spindle state.");
                }
                unless(idle, NOT_IDLE)
            }
            MachineCommand::Unlock => {
                if estop_pressed {
                    return refuse(ESTOP_PRESSED);
                }
                unless(state == MachineState::Alarm, "Unlock clears an alarm; the machine is not in one.")
            }
            MachineCommand::Home => {
                if !estop_released {
                    return refuse(ESTOP_UNKNOWN);
                }
                unless(
                    (idle || state == MachineState::Alarm) && spindle_stopped(telemetry),
                    "Homing requires an idle machine with the spindle stopped.",
                )
            }
            MachineCommand::Jog { .. }
            | MachineCommand::GoTo { .. }
            | MachineCommand::MoveTo { .. }
            | MachineCommand::Zero { .. }
            | MachineCommand::TouchOff { .. }
            | MachineCommand::SetWorkOffset { .. } => {
                if !estop_released {
                    return refuse(ESTOP_UNKNOWN);
                }
                if telemetry.spindle_on != Some(false) {
                    return refuse(SPINDLE_UNKNOWN);
                }
                unless(idle, NOT_IDLE)
            }
            // ZProbe's G38 takes its distances in mm whatever the unit mode, and reports the
            // contact in the controller's units.
            MachineCommand::ProbeTouch { .. } => {
                if !estop_released {
                    return refuse(ESTOP_UNKNOWN);
                }
                if telemetry.spindle_on != Some(false) {
                    return refuse(SPINDLE_UNKNOWN);
                }
                if telemetry.units != Units::Mm {
                    return refuse("Probe touches need the machine in millimetres (G21).");
                }
                unless(idle && no_job, "A probe touch requires an idle machine with no active program.")
            }
            MachineCommand::Vacuum { .. } | MachineCommand::VacuumAuto { .. } => {
                if estop_pressed {
                    return refuse(ESTOP_PRESSED);
                }
                unless(idle, NOT_IDLE)
            }
            MachineCommand::ClearHeightMap => {
                if telemetry.compensation.is_none() {
                    return refuse("The machine applies no height map.");
                }
                unless(
                    idle && no_job,
                    "Clearing the height map requires an idle machine with no active program.",
                )
            }
            MachineCommand::SetTool { .. } => {
                unless(idle && no_job, "Setting the tool requires an idle machine with no active program.")
            }
            MachineCommand::ChangeTool { .. } => {
                if !idle || !no_job {
                    return refuse("Changing the tool requires an idle machine with no active program.");
                }
                // The firmware halts a change while the spindle runs.
                unless(spindle_stopped(telemetry), "Stop the spindle before changing the tool.")
            }
        }
    }

    fn run(&self, telemetry: &Telemetry) -> Option<String> {
        if telemetry.state != MachineState::Idle || telemetry.job.is_some() {
            return refuse("Run requires an idle machine with no active program.");
        }
        if telemetry.estop != Some(false) {
            return refuse("The machine must report a released emergency stop before Run.");
        }
        if !spindle_stopped(telemetry) || telemetry.spindle_rpm != Some(0.0) {
            return refuse("Stop the spindle before starting a program.");
        }
        if telemetry.laser_mode != Some(false) {
            return refuse("Run requires the machine to report milling mode.");
        }
        if telemetry.bed_clean_auto.is_none() {
            return refuse(
                "The machine does not report its bed-clean mode; job completion cannot be verified.",
            );
        }
        None
    }

    fn read_height_map(&self, telemetry: &Telemetry, job: Option<&JobState>) -> Option<String> {
        let program_pause =
            job.and_then(|job| job.wait.as_ref()).map(|wait| wait.reason) == Some(WaitReason::ProgramPause);
        if program_pause && telemetry.state == MachineState::Pause {
            return None;
        }
        unless(
            telemetry.state == MachineState::Idle && telemetry.job.is_none(),
            "The machine must be idle, or paused at a program pause.",
        )
    }
}
