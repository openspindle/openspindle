//! What a request for approval asks, in words: the exact command with its values, and what it
//! would act on. Every machine command is described by name; nothing falls back to a bare label.

use std::time::{Duration, Instant};

use openspindle_app::{
    AppState, ApprovalRequest, Command, MachineCmd, Origin, ProjectCmd, ShellCmd, availability,
};
use openspindle_ports::composition::{JointState, NodeId, NodePath, OccurrenceEdit, PositionBasis, Relation};
use openspindle_ports::{
    AssistMode, Axis, ChoiceKey, ConfigurationChange, ConnectRequest, Edit, GoToTarget, MachineCommand,
    MachineState, OperationId, OutlineTargetKind, ParamKey, ParamValue, PcbChange, RuleSeverity, SetupId,
    ToolpathData, WriteAnchorsRequest,
};

use crate::format::{clock_text, count, duration_text, measurement, number_text};
use crate::presenter::param_words::param_label;
use crate::vm::{ActionVm, ApprovalVm, ApprovalsVm, BadgeVm, ReadingVm, Tone};

/// The approvals on show: how many wait, and the oldest one in full; with how soon its age
/// text changes.
pub(crate) fn approvals(
    state: &AppState,
    now: Instant,
    memo: &mut Option<(openspindle_app::ApprovalId, Description)>,
) -> (ApprovalsVm, Option<Duration>) {
    let current = state.approvals.front().map(|request| {
        let description = match memo {
            Some((id, description)) if *id == request.id => description.clone(),
            _ => {
                let description = describe_request(request, state);
                *memo = Some((request.id, description.clone()));
                description
            }
        };
        approval(state, request, description, now)
    });
    if current.is_none() {
        *memo = None;
    }
    // The age counts whole seconds: it next changes when the next second since the request is
    // up.
    let repaint = state.approvals.front().map(|request| {
        let asked = now.saturating_duration_since(request.made_at);
        let into_second = Duration::from_nanos(u64::from(asked.subsec_nanos()));
        (Duration::from_secs(1) - into_second).max(Duration::from_millis(10))
    });
    (
        ApprovalsVm {
            count: state.approvals.len(),
            badge: BadgeVm::new(count(state.approvals.len(), "request", "requests"), Tone::Outline),
            current,
        },
        repaint,
    )
}

/// A request's title and details, made once per request.
pub(crate) type Description = (String, Vec<ReadingVm>);

fn approval(
    state: &AppState,
    request: &ApprovalRequest,
    (title, mut details): Description,
    now: Instant,
) -> ApprovalVm {
    // Where the tool is now changes while the request waits: read it fresh each frame.
    details.extend(live_readings(&request.command, state));
    let id = request.id;
    let approve = Command::Shell(ShellCmd::Approve(id));
    let deny = Command::Shell(ShellCmd::Deny(id));
    let asked = now.saturating_duration_since(request.made_at);
    let left = request.expires_at().saturating_duration_since(now);
    ApprovalVm {
        id,
        client: client(&request.origin),
        title,
        details,
        warning: warning(state),
        // Approving runs the requested command: it is as available as that command is now.
        approve: ActionVm::new("Approve", approve, availability(state, &request.command).into()),
        deny: ActionVm::new("Deny", deny.clone(), availability(state, &deny).into()),
        age: format!(
            "asked {} ago · expires in {}",
            duration_text(asked.as_secs_f64().floor()),
            clock_text(left.as_secs_f64().ceil())
        ),
    }
}

fn client(origin: &Origin) -> String {
    match origin {
        Origin::Agent { client } => format!("Agent “{client}”"),
        Origin::Script => "Script".to_owned(),
        Origin::User => "You".to_owned(),
    }
}

/// What the machine's snapshot says the user should weigh before approving.
fn warning(state: &AppState) -> Option<String> {
    let snapshot = &state.machine.snapshot;
    if let Some(lockout) = &snapshot.lockout {
        return Some(lockout.reason.clone());
    }
    if snapshot.job_active() {
        return Some("A job is running.".to_owned());
    }
    match snapshot.telemetry.as_ref().map(|telemetry| telemetry.state) {
        Some(MachineState::Alarm) => Some("The machine is in alarm.".to_owned()),
        _ => None,
    }
}

fn reading(label: &'static str, value: String, unit: &'static str) -> ReadingVm {
    ReadingVm::new(label, value, unit)
}

fn signed_mm(value: f64) -> String {
    match value.is_finite() {
        true => format!("{value:+.3}"),
        false => String::new(),
    }
}

fn describe_request(request: &ApprovalRequest, state: &AppState) -> Description {
    match &request.command {
        Command::Machine(MachineCmd::Run) => describe_run(request.context.run.as_ref(), state),
        command => describe(command, state),
    }
}

/// The title and details of `command` as it would run on `state`.
pub(crate) fn describe(command: &Command, state: &AppState) -> Description {
    match command {
        Command::Machine(cmd) => describe_machine(cmd, state),
        Command::Project(cmd) => describe_project(cmd, state),
        Command::Edit(edit) => describe_edit(edit, state),
        Command::Undo => match state.workspace.history.undo_step() {
            Some(step) => (format!("Undo “{}”", step.label), Vec::new()),
            None => ("Undo (nothing to undo)".to_owned(), Vec::new()),
        },
        Command::UndoStep(step) => {
            match state.workspace.history.undo_step().filter(|latest| latest.id == *step) {
                Some(latest) => (format!("Undo “{}”", latest.label), Vec::new()),
                None => ("Undo (no longer the latest change)".to_owned(), Vec::new()),
            }
        }
        Command::Redo => match state.workspace.history.redo_step() {
            Some(step) => (format!("Redo “{}”", step.label), Vec::new()),
            None => ("Redo (nothing to redo)".to_owned(), Vec::new()),
        },
        // They change only how the app shows things: the label says all there is.
        Command::Shell(_)
        | Command::View(_)
        | Command::Playback(_)
        | Command::Prepare(_)
        | Command::Job(_)
        | Command::Device(_)
        | Command::Import(_)
        | Command::Model(_)
        | Command::Material(_)
        | Command::Pcb(_)
        | Command::Help(_)
        | Command::Report(_)
        | Command::Tools(_)
        | Command::Flow(_) => (command.label().to_owned(), Vec::new()),
    }
}

fn setup_label(state: &AppState, plate: &SetupId) -> String {
    state.workspace.outline.setup(plate).map_or_else(|| plate.to_string(), |plate| plate.label.clone())
}

fn describe_machine(cmd: &MachineCmd, state: &AppState) -> Description {
    let snapshot = &state.machine.snapshot;
    let device = snapshot.connection.device.as_ref();
    match cmd {
        MachineCmd::Discover => ("Find machines on the network".to_owned(), Vec::new()),
        MachineCmd::Connect(request) => describe_connect(request, state),
        MachineCmd::Disconnect(request) => {
            let name =
                device.map_or_else(|| "the machine".to_owned(), |d| format!("{} ({})", d.name, d.host));
            let mut details = Vec::new();
            if request.confirmed == Some(true) {
                details.push(reading("Running job", "Keeps running without this app".to_owned(), ""));
            }
            (format!("Disconnect from {name}"), details)
        }
        MachineCmd::Command(command) => describe_command(command),
        MachineCmd::ConsoleLine(line) => (format!("Send “{line}”"), vec![reading("Line", line.clone(), "")]),
        MachineCmd::Reset { .. } => (
            "Reset the machine".to_owned(),
            vec![reading("Effect", "Its controller restarts and stops anything it is doing".to_owned(), "")],
        ),
        // Run is described from the request's own program (`describe_run`); this is the
        // program that would run now.
        MachineCmd::Run => {
            let program = openspindle_app::ready_program(state);
            describe_run(program.as_ref(), state)
        }
        MachineCmd::Stop => ("Stop the machine".to_owned(), Vec::new()),
        MachineCmd::DismissJob => ("Dismiss the Finished Job".to_owned(), Vec::new()),
        MachineCmd::ReadAnchors => ("Read the machine's anchors".to_owned(), Vec::new()),
        MachineCmd::ReadHeightMap => ("Read the machine's height map".to_owned(), Vec::new()),
        MachineCmd::ReadSwitches => ("Read the machine's switches".to_owned(), Vec::new()),
        MachineCmd::ReadConfiguration => ("Read the machine's configuration".to_owned(), Vec::new()),
        MachineCmd::WriteAnchors(request) => describe_write_anchors(request),
        MachineCmd::WriteConfiguration(request) => describe_write_configuration(&request.change),
    }
}

fn describe_write_anchors(request: &WriteAnchorsRequest) -> Description {
    let mut details = Vec::new();
    for anchor in &request.anchors {
        let at = format!("X{} Y{}", measurement(anchor.x), measurement(anchor.y));
        details.push(ReadingVm::new(format!("Anchor {}", anchor.id), at, "mm"));
    }
    ("Store anchors on the machine".to_owned(), details)
}

fn describe_write_configuration(change: &ConfigurationChange) -> Description {
    let title = "Save the machine's configuration".to_owned();
    match change {
        ConfigurationChange::Content { content } => {
            let lines = number_text(Some(content.lines().count() as f64), 0);
            (title, vec![reading("Content", lines, "lines")])
        }
        ConfigurationChange::VacuumDefaultPower { vacuum_default_power } => {
            (title, vec![reading("Vacuum Default Power", number_text(Some(*vacuum_default_power), 0), "%")])
        }
        ConfigurationChange::CameraPicture { camera_picture } => (
            title,
            vec![reading(
                "Camera Picture",
                format!("{} × {}", camera_picture.width, camera_picture.height),
                "px",
            )],
        ),
    }
}

fn describe_connect(request: &ConnectRequest, state: &AppState) -> Description {
    let found = state.machine.devices.iter().find(|d| d.host == request.host && d.port == request.port);
    let name = request.name.clone().or_else(|| found.map(|d| d.name.clone()));
    let address = format!("{}:{}", request.host, request.port);
    let title = match name {
        Some(name) => format!("Connect to {name} ({address})"),
        None => format!("Connect to {address}"),
    };
    let mut details = vec![reading("Address", address, "")];
    if request.confirmed == Some(true) {
        details.push(reading("Running job", "Keeps running on the machine it leaves".to_owned(), ""));
    }
    (title, details)
}

/// Where the tool is now on the axes `command` moves or sets, in work coordinates: made each
/// frame, never memoised with the request.
fn live_readings(command: &Command, state: &AppState) -> Vec<ReadingVm> {
    let work = state.machine.snapshot.telemetry.as_ref().and_then(|telemetry| telemetry.work);
    let at = |axis: Axis| {
        let label = match axis {
            Axis::X => "Now at X",
            Axis::Y => "Now at Y",
            Axis::Z => "Now at Z",
        };
        reading(label, number_text(work.map(|p| p.axis(axis)), 3), "mm")
    };
    match command {
        Command::Machine(MachineCmd::Command(command)) => match command {
            MachineCommand::Jog { axis, .. } | MachineCommand::TouchOff { axis, .. } => vec![at(*axis)],
            MachineCommand::Zero { axes } => axes.iter().map(|&axis| at(axis)).collect(),
            MachineCommand::GoTo { .. } => Axis::ALL.iter().map(|&axis| at(axis)).collect(),
            MachineCommand::Home
            | MachineCommand::Unlock
            | MachineCommand::SetWorkOffset { .. }
            | MachineCommand::MoveTo { .. }
            | MachineCommand::ProbeTouch { .. }
            | MachineCommand::SpindleStart { .. }
            | MachineCommand::SpindleStop
            | MachineCommand::Light { .. }
            | MachineCommand::LightOffWhenIdle { .. }
            | MachineCommand::Beep { .. }
            | MachineCommand::Vacuum { .. }
            | MachineCommand::VacuumAuto { .. }
            | MachineCommand::FeedOverride { .. }
            | MachineCommand::SpindleOverride { .. }
            | MachineCommand::Pause
            | MachineCommand::Resume
            | MachineCommand::ConfirmToolChange
            | MachineCommand::ClearHeightMap
            | MachineCommand::SetTool { .. }
            | MachineCommand::ChangeTool { .. } => Vec::new(),
        },
        // Only a manual machine command moves or sets an axis.
        Command::Machine(
            MachineCmd::Discover
            | MachineCmd::Connect(_)
            | MachineCmd::Disconnect(_)
            | MachineCmd::ConsoleLine(_)
            | MachineCmd::Reset { .. }
            | MachineCmd::Run
            | MachineCmd::Stop
            | MachineCmd::DismissJob
            | MachineCmd::ReadAnchors
            | MachineCmd::ReadHeightMap
            | MachineCmd::ReadSwitches
            | MachineCmd::ReadConfiguration
            | MachineCmd::WriteAnchors(_)
            | MachineCmd::WriteConfiguration(_),
        )
        | Command::Project(_)
        | Command::Edit(_)
        | Command::Undo
        | Command::UndoStep(_)
        | Command::Redo
        | Command::Shell(_)
        | Command::View(_)
        | Command::Playback(_)
        | Command::Prepare(_)
        | Command::Job(_)
        | Command::Device(_)
        | Command::Import(_)
        | Command::Model(_)
        | Command::Material(_)
        | Command::Pcb(_)
        | Command::Help(_)
        | Command::Report(_)
        | Command::Tools(_)
        | Command::Flow(_) => Vec::new(),
    }
}

fn describe_command(command: &MachineCommand) -> Description {
    match command {
        MachineCommand::Jog { axis, distance, speed_scale } => {
            let speed = number_text(Some(speed_scale * 100.0), 0);
            (
                format!("Jog {} {} mm at {speed} %", crate::format::axis_letter(*axis), signed_mm(*distance)),
                vec![
                    reading("Axis", crate::format::axis_letter(*axis).to_owned(), ""),
                    reading("Distance", signed_mm(*distance), "mm"),
                    reading("Speed", speed, "% of the maximum"),
                ],
            )
        }
        MachineCommand::Home => ("Home all axes".to_owned(), Vec::new()),
        MachineCommand::Unlock => ("Unlock the machine (clear its alarm)".to_owned(), Vec::new()),
        MachineCommand::Zero { axes } => {
            let names: Vec<&str> = axes.iter().map(|&axis| crate::format::axis_letter(axis)).collect();
            (format!("Zero {}", names.join(", ")), Vec::new())
        }
        MachineCommand::TouchOff { axis, position } => (
            format!("Touch off {} at {} mm", crate::format::axis_letter(*axis), measurement(*position)),
            vec![reading("Work Position", measurement(*position), "mm")],
        ),
        MachineCommand::SetWorkOffset { x, y, z: Some(z) } => (
            format!(
                "Set work offset X{} Y{} Z{} (machine)",
                measurement(*x),
                measurement(*y),
                measurement(*z)
            ),
            vec![
                reading("Machine X", measurement(*x), "mm"),
                reading("Machine Y", measurement(*y), "mm"),
                reading("Machine Z", measurement(*z), "mm"),
            ],
        ),
        MachineCommand::SetWorkOffset { x, y, z: None } => (
            format!("Set work offset X{} Y{} (machine)", measurement(*x), measurement(*y)),
            vec![reading("Machine X", measurement(*x), "mm"), reading("Machine Y", measurement(*y), "mm")],
        ),
        MachineCommand::GoTo { target } => {
            let target = match target {
                GoToTarget::Clearance => "the clearance height",
                GoToTarget::Origin => "the work origin",
                GoToTarget::Anchor1 => "Anchor 1",
                GoToTarget::Anchor2 => "Anchor 2",
            };
            (
                format!("Go to {target}"),
                vec![reading("Path", "Up to the clearance height first".to_owned(), "")],
            )
        }
        MachineCommand::MoveTo { x, y, z, approach } => {
            let mut title = format!("Move to X{} Y{}", measurement(*x), measurement(*y));
            let mut details = vec![
                reading("Machine X", measurement(*x), "mm"),
                reading("Machine Y", measurement(*y), "mm"),
            ];
            if let Some(z) = z {
                title.push_str(&format!(" Z{}", measurement(*z)));
                details.push(reading("Machine Z", measurement(*z), "mm"));
            }
            if let Some(approach) = approach {
                details.push(reading("Down at a Feed", measurement(approach.distance), "mm"));
                details.push(reading("Feed", measurement(approach.feed), "mm/min"));
            }
            details.push(reading("Path", "Up to the clearance height first".to_owned(), ""));
            (format!("{title} (machine)"), details)
        }
        MachineCommand::ProbeTouch { from, to, feed } => {
            let axes = |at: &[f64; 3]| {
                format!("X{} Y{} Z{}", measurement(at[0]), measurement(at[1]), measurement(at[2]))
            };
            let details = vec![
                reading("From", axes(from), "mm"),
                reading("Towards", axes(to), "mm"),
                reading("Feed", measurement(*feed), "mm/min"),
                reading("Path", "Back to where it started after the contact".to_owned(), ""),
            ];
            (format!("Probe touch towards {} (machine)", axes(to)), details)
        }
        MachineCommand::SpindleStart { rpm } => {
            let rpm = number_text(Some(*rpm), 0);
            (format!("Start the spindle at {rpm} rpm"), vec![reading("Speed", rpm, "rpm")])
        }
        MachineCommand::SpindleStop => ("Stop the spindle".to_owned(), Vec::new()),
        MachineCommand::Light { enabled } => {
            (format!("Turn the work light {}", on_off(*enabled)), Vec::new())
        }
        MachineCommand::FeedOverride { percent } => {
            (format!("Set the feed override to {percent} %"), vec![reading("Feed", percent.to_string(), "%")])
        }
        MachineCommand::SpindleOverride { percent } => (
            format!("Set the spindle override to {percent} %"),
            vec![reading("Spindle", percent.to_string(), "%")],
        ),
        MachineCommand::Pause => ("Pause the job".to_owned(), Vec::new()),
        MachineCommand::Resume => ("Resume the job".to_owned(), Vec::new()),
        MachineCommand::ConfirmToolChange => ("Confirm the tool is installed".to_owned(), Vec::new()),
        MachineCommand::LightOffWhenIdle { .. } => ("Turn the work light off".to_owned(), Vec::new()),
        MachineCommand::Beep { enabled } => (format!("Turn the beep {}", on_off(*enabled)), Vec::new()),
        MachineCommand::Vacuum { enabled } => (format!("Turn the vacuum {}", on_off(*enabled)), Vec::new()),
        MachineCommand::VacuumAuto { enabled } => {
            let title = match enabled {
                true => "Run the vacuum with the spindle",
                false => "Stop running the vacuum with the spindle",
            };
            (title.to_owned(), Vec::new())
        }
        MachineCommand::ClearHeightMap => ("Stop applying the height map".to_owned(), Vec::new()),
        MachineCommand::SetTool { tool } => match tool.round() as i32 {
            ..0 => ("Tell the machine its spindle holds no tool".to_owned(), Vec::new()),
            tool => (
                format!("Tell the machine its spindle holds T{tool}"),
                vec![reading("Tool", format!("T{tool}"), "")],
            ),
        },
        MachineCommand::ChangeTool { tool } => {
            (format!("Change to T{tool}"), vec![reading("Tool", format!("T{tool}"), "")])
        }
    }
}

fn on_off(enabled: bool) -> &'static str {
    match enabled {
        true => "on",
        false => "off",
    }
}

/// Run of the program captured in the request: its setup and plan.
fn describe_run(program: Option<&openspindle_app::RunApproval>, state: &AppState) -> Description {
    let Some(run) = program else {
        return ("Run (no program was ready when it was asked)".to_owned(), Vec::new());
    };
    let plate = &run.setup;
    let label = setup_label(state, plate);
    let title = format!("Run “{label}”");
    let mut details = vec![reading("Setup", label, "")];
    if let Some(device) = &state.machine.snapshot.connection.device {
        details.push(reading("Machine", format!("{} ({})", device.name, device.host), ""));
    }
    let slot = state.toolpaths.get(plate);
    let data = slot.and_then(|slot| slot.ready()).filter(|data| data.key == run.key);
    let Some(data) = data else {
        details.push(reading("Program", "Changed since it was asked: the request expires".to_owned(), ""));
        return (title, details);
    };
    let lines = data.program.lines().count();
    details.push(reading("Program", number_text(Some(lines as f64), 0), "lines"));
    let skip = run.kept_tool.map_or_else(|| "Off".to_owned(), |tool| format!("On (T{tool})"));
    details.push(reading("Skip First Tool Change", skip, ""));
    if let Some(line) = run.start_line {
        details.push(reading("Start Line", number_text(Some(line as f64), 0), ""));
    }
    details.push(reading("Moves", number_text(Some(data.len() as f64), 0), ""));
    if let Some(timing) = slot.and_then(|slot| slot.timing.as_ref()) {
        let time = reading("Estimated Time", duration_text(f64::from(timing.total_s)), "");
        details.push(time.with_hint(crate::presenter::job_timeline::timing_hint(timing.basis)));
    }
    if let Some((min, max)) = path_bounds(data) {
        for (i, label) in [(0, "Toolpath X"), (1, "Toolpath Y"), (2, "Toolpath Z")] {
            details.push(reading(label, format!("{} to {}", measurement(min[i]), measurement(max[i])), "mm"));
        }
    }
    (title, details)
}

/// The box around every move's ends, work coordinates.
fn path_bounds(data: &ToolpathData) -> Option<([f64; 3], [f64; 3])> {
    let mut bounds: Option<([f64; 3], [f64; 3])> = None;
    for (from, to) in data.from.iter().zip(data.to.iter()) {
        for p in [from, to] {
            let p = p.map(f64::from);
            bounds = Some(match bounds {
                None => (p, p),
                Some((lo, hi)) => ([0, 1, 2].map(|i| lo[i].min(p[i])), [0, 1, 2].map(|i| hi[i].max(p[i]))),
            });
        }
    }
    bounds
}

fn describe_project(cmd: &ProjectCmd, state: &AppState) -> Description {
    let name = &state.workspace.outline.name;
    match cmd {
        ProjectCmd::New => (format!("Start a new project in place of “{name}”"), Vec::new()),
        ProjectCmd::Open(Some(path)) => {
            (format!("Open “{}”", path.display()), vec![reading("Replaces", name.clone(), "")])
        }
        ProjectCmd::Open(None) => ("Open a project chosen in a file dialog".to_owned(), Vec::new()),
        ProjectCmd::Save => match &state.workspace.file {
            Some(file) => (format!("Save “{name}” to “{}”", file.display()), Vec::new()),
            None => (format!("Save “{name}” (it has no file yet)"), Vec::new()),
        },
        ProjectCmd::SaveAs(Some(path)) => (format!("Save “{name}” as “{}”", path.display()), Vec::new()),
        ProjectCmd::SaveAs(None) => (format!("Save “{name}” where a file dialog says"), Vec::new()),
    }
}

/// An occurrence of `setup`'s setup by its name, else its id.
fn use_name(state: &AppState, plate: &SetupId, id: &str) -> String {
    let outline = state.workspace.outline.setup(plate);
    outline
        .and_then(|outline| outline.use_node(id))
        .map_or_else(|| id.to_owned(), |member| member.name.clone())
}

/// An occurrence's placement in words: what it is placed on, or the constraints that place it.
fn relation_reading(state: &AppState, plate: &SetupId, relation: &Relation) -> ReadingVm {
    match relation {
        Relation::Joint { to: on, .. } => {
            reading("Placed on", use_name(state, plate, on.occurrence.as_str()), "")
        }
        Relation::Constrained { constraints: mates, .. } => {
            let kinds: Vec<&str> = mates.iter().map(|mate| mate.kind().label()).collect();
            reading("Mated by", kinds.join(", "), "")
        }
    }
}

/// A node path in words: the model's root, or the nodes down to it.
fn node_path_text(path: &NodePath) -> String {
    match path.0.is_empty() {
        true => "Its root".to_owned(),
        false => path.0.iter().map(NodeId::as_str).collect::<Vec<_>>().join(" / "),
    }
}

fn position_basis_text(basis: &PositionBasis) -> &'static str {
    match basis {
        PositionBasis::Nominal => "Nominal",
        PositionBasis::Measured { .. } => "Measured",
        PositionBasis::Estimated => "Estimated",
    }
}

fn describe_use_edit(plate: &SetupId, edit: &OccurrenceEdit, state: &AppState) -> Description {
    let setup = setup_label(state, plate);
    let named = |id: &NodeId| use_name(state, plate, id.as_str());
    match edit {
        OccurrenceEdit::Add { member } => {
            let mut details = Vec::new();
            if let Some(relation) = &member.relation {
                details.push(relation_reading(state, plate, relation));
            }
            (format!("Add {} to {setup}", member.name), details)
        }
        OccurrenceEdit::Mount { id, relation } => {
            (format!("Place {} of {setup}", named(id)), vec![relation_reading(state, plate, relation)])
        }
        OccurrenceEdit::Joint { id, node, state: joint } => {
            let value = match joint {
                None => "Where its model has it".to_owned(),
                Some(JointState::Value { value }) => measurement(*value),
                Some(JointState::Contact { other, .. }) => format!("Touching {}", named(&other.occurrence)),
            };
            (
                format!("Move a joint of {} in {setup}", named(id)),
                vec![reading("Node", node_path_text(node), ""), reading("Joint", value, "")],
            )
        }
        OccurrenceEdit::Pose { id, node, pose } => {
            let mut details = vec![reading("Node", node_path_text(node), "")];
            match pose {
                None => details.push(reading("Pose", "Where its model has it".to_owned(), "")),
                Some(pose) => {
                    for (label, axis) in [("X", 0), ("Y", 1), ("Z", 2)] {
                        details.push(reading(label, measurement(pose.origin[axis]), "mm"));
                    }
                }
            }
            (format!("Pose a node of {} in {setup}", named(id)), details)
        }
        OccurrenceEdit::Flags { id, flags } => {
            let mut details = Vec::new();
            for (label, value) in [
                ("Grounded", flags.grounded),
                ("Suppressed", flags.suppressed),
                ("The tool may cut it", flags.machinable),
            ] {
                if let Some(value) = value {
                    details.push(reading(label, on_off(value).to_owned(), ""));
                }
            }
            (format!("Change the flags of {} in {setup}", named(id)), details)
        }
        OccurrenceEdit::Certainty { id, certainty } => (
            format!("Set how sure {setup} is of {}", named(id)),
            vec![reading("Position Basis", position_basis_text(certainty).to_owned(), "")],
        ),
        OccurrenceEdit::Move { id, delta } => (
            format!("Move {} of {setup}", named(id)),
            vec![
                reading("X", signed_mm(delta[0]), "mm"),
                reading("Y", signed_mm(delta[1]), "mm"),
                reading("Z", signed_mm(delta[2]), "mm"),
            ],
        ),
        OccurrenceEdit::Rename { id, name } => {
            (format!("Rename {} in {setup}", named(id)), vec![reading("Name", name.clone(), "")])
        }
        OccurrenceEdit::Remove { id } => (format!("Remove {} from {setup}", named(id)), Vec::new()),
    }
}

fn assist_text(mode: AssistMode) -> &'static str {
    match mode {
        AssistMode::Device => "As the machine has it",
        AssistMode::On => "On",
        AssistMode::Off => "Off",
    }
}

fn severity_text(severity: RuleSeverity) -> &'static str {
    match severity {
        RuleSeverity::Error => "Error",
        RuleSeverity::Warning => "Warning",
        RuleSeverity::Ignore => "Ignore",
    }
}

fn param_value_text(value: &ParamValue) -> String {
    match value {
        ParamValue::Unset => "Not set".to_owned(),
        ParamValue::Number(value) => number_text(Some(*value), 3),
        ParamValue::Integer(value) => value.to_string(),
        ParamValue::Bool(value) => on_off(*value).to_owned(),
        ParamValue::Text(value) => value.clone(),
        ParamValue::Choice(choice) => choice_text(choice),
        ParamValue::Point([x, y, z]) => {
            format!("X{} Y{} Z{}", measurement(*x), measurement(*y), measurement(*z))
        }
        ParamValue::Edges(edges) => format!("{} edges", edges.len()),
        ParamValue::Apply => "Apply".to_owned(),
    }
}

/// A choice as an approval names it.
fn choice_text(choice: &ChoiceKey) -> String {
    match choice {
        ChoiceKey::Strategy(id) => id.label().to_owned(),
        ChoiceKey::Tool(id) | ChoiceKey::Anchor(id) | ChoiceKey::Pcb(id) => id.clone(),
        ChoiceKey::OutlineTarget(OutlineTargetKind::Toolpath) => "Toolpath Bounds".to_owned(),
        ChoiceKey::OutlineTarget(OutlineTargetKind::Edges) => "Edges".to_owned(),
        ChoiceKey::Target(target) => target.id().to_owned(),
        ChoiceKey::Geometry(geometry) => geometry.key(),
        ChoiceKey::ProbePosition => "Probe Position".to_owned(),
    }
}

/// A tool number in a title: T3, or the program's own tool.
fn tool_number_text(number: Option<i64>) -> String {
    match number {
        None => "the program's tool".to_owned(),
        Some(number) => format!("T{number}"),
    }
}

fn point_text(at: &[f64; 3]) -> String {
    format!("X{} Y{} Z{}", measurement(at[0]), measurement(at[1]), measurement(at[2]))
}

fn describe_edit(edit: &Edit, state: &AppState) -> Description {
    let outline = &state.workspace.outline;
    let operation_name = |plate: &SetupId, operation: &OperationId| {
        outline
            .setup(plate)
            .and_then(|p| p.operations.iter().find(|o| &o.id == operation))
            .map_or_else(|| operation.to_string(), |o| o.name.clone())
    };
    // An operation's setting as its editor labels it.
    let param_label = |plate: &SetupId, operation: &OperationId, key: &ParamKey| {
        let found = outline.setup(plate).and_then(|p| p.operations.iter().find(|o| &o.id == operation));
        let own = found.and_then(|o| o.params.iter().find(|param| &param.key == key));
        let pcb =
            found.and_then(|o| o.pcb.as_ref()).and_then(|pcb| pcb.params.iter().find(|p| &p.key == key));
        own.or(pcb).map_or_else(|| key.text(), |param| param_label(&param.key).to_owned())
    };
    let setup = |plate: &SetupId| setup_label(state, plate);
    let plain = |title: String| (title, Vec::new());
    match edit {
        Edit::SelectSetup(Some(plate)) => plain(format!("Select “{}”", setup(plate))),
        Edit::SelectSetup(None) => plain("Clear the Setup Selection".to_owned()),
        Edit::RenameSetup { setup: plate, name } => plain(format!("Rename “{}” to “{name}”", setup(plate))),
        Edit::RenameOperation { setup: plate, operation, name } => {
            plain(format!("Rename “{}” to “{name}”", operation_name(plate, operation)))
        }
        Edit::SuppressOperation { setup: plate, operation, suppressed } => {
            let verb = match suppressed {
                true => "Suppress",
                false => "Unsuppress",
            };
            plain(format!("{verb} “{}” of {}", operation_name(plate, operation), setup(plate)))
        }
        Edit::SetupsAdd { setups: plates, select } => (
            format!("Add {} setups", plates.len()),
            vec![
                reading("Setups", plates.len().to_string(), ""),
                reading("Selected", on_off(*select).to_owned(), ""),
            ],
        ),
        Edit::SetupKeep { setup: plate } => plain(format!("Keep “{}”", setup(plate))),
        Edit::SetupRemove { setup: plate } => plain(format!("Remove “{}”", setup(plate))),
        Edit::SetupMove { setup: plate, target } => {
            plain(format!("Move “{}” to where “{}” is", setup(plate), setup(target)))
        }
        Edit::SetupAssists { setup: plate, patch } => {
            let mut details = Vec::new();
            if let Some(assists) = &patch.assists {
                for (label, mode) in [
                    ("Vacuum", assists.vacuum),
                    ("Blow", assists.blow),
                    ("Bed Clean", assists.bed_clean),
                    ("Anti-static", assists.anti_static),
                ] {
                    details.push(reading(label, assist_text(mode).to_owned(), ""));
                }
            }
            (format!("Change the assists of “{}”", setup(plate)), details)
        }
        Edit::SetupStockRemove { setup: plate } => plain(format!("Remove the stock of “{}”", setup(plate))),
        Edit::ProjectModel { model, .. } => plain(format!("Change the project's model “{model}”")),
        Edit::SetupPart { setup: plate, model: Some(model) } => (
            format!("Set the part of “{}” to “{}”", setup(plate), model.name),
            vec![reading("STEP file", number_text(Some(model.step.len() as f64 / 1024.0), 0), "KB")],
        ),
        Edit::SetupPart { setup: plate, model: None } => {
            plain(format!("Remove the part of “{}”", setup(plate)))
        }
        Edit::SetupDismissNotice { setup: plate, notice } => {
            let message = outline
                .setup(plate)
                .and_then(|p| p.notices.iter().find(|n| &n.id == notice))
                .map_or_else(|| notice.clone(), |n| n.message.clone());
            (format!("Dismiss a notice of “{}”", setup(plate)), vec![reading("Notice", message, "")])
        }
        Edit::GroupsSet { setup: plate, groups } => {
            let details = groups
                .iter()
                .map(|group| {
                    reading("Group", format!("{} ({} sections)", group.name, group.section_ids.len()), "")
                })
                .collect();
            (format!("Set the section groups of “{}”", setup(plate)), details)
        }
        Edit::Occurrence { setup: plate, edit: used, .. } => describe_use_edit(plate, used, state),
        Edit::SetupMachine { setup: plate, model } => {
            plain(format!("Set up “{}” on the machine “{}”", setup(plate), model.name))
        }
        Edit::ModelsPut { models } => {
            let details = models.iter().map(|model| reading("Model", model.name.clone(), "")).collect();
            (format!("Update {} models", models.len()), details)
        }
        Edit::OperationAdd { setup: plate, index, .. } => {
            let mut details = Vec::new();
            if let Some(index) = index {
                details.push(reading("Position", (index + 1).to_string(), ""));
            }
            (format!("Add an operation to {}", setup(plate)), details)
        }
        Edit::OperationRemove { setup: plate, operation } => {
            plain(format!("Remove “{}” from {}", operation_name(plate, operation), setup(plate)))
        }
        Edit::OperationDuplicate { setup: plate, operation, .. } => {
            plain(format!("Duplicate “{}” of {}", operation_name(plate, operation), setup(plate)))
        }
        Edit::OperationMoveToSetup { setup: plate, operation, to_plate } => plain(format!(
            "Move “{}” from {} to {}",
            operation_name(plate, operation),
            setup(plate),
            setup(to_plate)
        )),
        Edit::OperationMove { setup: plate, operation, index } => (
            format!("Move “{}” within {}", operation_name(plate, operation), setup(plate)),
            vec![reading("Position", (index + 1).to_string(), "")],
        ),
        Edit::OperationStopBefore { setup: plate, operation, stop_before } => {
            let verb = match stop_before {
                true => "Pause the program before",
                false => "Stop pausing the program before",
            };
            plain(format!("{verb} “{}” of {}", operation_name(plate, operation), setup(plate)))
        }
        Edit::OperationSuppressParts { setup: plate, operation, points } => (
            format!("Leave paths out of “{}” of {}", operation_name(plate, operation), setup(plate)),
            vec![reading("Paths Left Out", points.len().to_string(), "")],
        ),
        Edit::OperationSource { setup: plate, operation, .. } => {
            plain(format!("Replace the source of “{}” of {}", operation_name(plate, operation), setup(plate)))
        }
        Edit::OperationParam { setup: plate, operation, key, value, .. } => (
            format!("Change a setting of “{}” of {}", operation_name(plate, operation), setup(plate)),
            vec![
                reading("Setting", param_label(plate, operation, key), ""),
                reading("Value", param_value_text(value), ""),
            ],
        ),
        Edit::OperationTools { setup: plate, operation, tools } => {
            let details = tools
                .iter()
                .map(|binding| {
                    reading("Tool", format!("{} for {}", binding.tool, tool_number_text(binding.number)), "")
                })
                .collect();
            (format!("Give “{}” of {} its tools", operation_name(plate, operation), setup(plate)), details)
        }
        Edit::ProbingAdd { setup: plate, strategy, .. } => (
            format!("Add a probing operation to {}", setup(plate)),
            vec![reading("Strategy", strategy.label().to_owned(), "")],
        ),
        Edit::PcbAdd { setup: plate, files } => {
            let title = match plate {
                Some(plate) => format!("Add PCB files to {}", setup(plate)),
                None => "Add PCB files to a new setup".to_owned(),
            };
            (title, files.iter().map(|file| reading("File", file.name.clone(), "")).collect())
        }
        Edit::PcbSet { setup: plate, operation, change, .. } => {
            let details = match change {
                PcbChange::Kind(kind) => vec![reading("Makes", kind.clone(), "")],
                PcbChange::Value { key, value } => vec![
                    reading("Setting", param_label(plate, operation, key), ""),
                    reading("Value", param_value_text(value), ""),
                ],
                PcbChange::Tool { tool, preset } => {
                    let mut details = vec![reading("Tool", tool.clone(), "")];
                    if let Some(preset) = preset {
                        details.push(reading("Cutting Preset", preset.clone(), ""));
                    }
                    details
                }
                PcbChange::File(file) => vec![reading("File", file.name.clone(), "")],
                PcbChange::Retry => Vec::new(),
            };
            (format!("Change “{}” of {}", operation_name(plate, operation), setup(plate)), details)
        }
        Edit::PcbGenerated { setup: plate, operation, result, .. } => {
            let details = match result {
                Ok(program) => {
                    vec![reading("Program", number_text(Some(program.lines().count() as f64), 0), "lines")]
                }
                Err(why) => vec![reading("Refused", why.clone(), "")],
            };
            (
                format!("Store what was made of “{}” of {}", operation_name(plate, operation), setup(plate)),
                details,
            )
        }
        Edit::ToolAssign { setup: plate, number, tool } => (
            format!("Assign a tool to {} of {}", tool_number_text(*number), setup(plate)),
            vec![reading("Tool", tool.clone().unwrap_or_else(|| "No tool".to_owned()), "")],
        ),
        Edit::ToolRenumber { setup: plate, from, to } => {
            plain(format!("Renumber T{from} to T{to} in {}", setup(plate)))
        }
        Edit::LibraryTools { tools, .. } => (
            "Change the project's tool library".to_owned(),
            vec![reading("Tools", tools.len().to_string(), "")],
        ),
        Edit::RuleSettingsSet { settings } => {
            let details = settings
                .0
                .iter()
                .map(|set| {
                    let limit = set
                        .limit
                        .map_or_else(String::new, |limit| format!(", limit {}", number_text(Some(limit), 3)));
                    reading("Rule", format!("{}: {}{limit}", set.rule, severity_text(set.severity)), "")
                })
                .collect();
            ("Change the design rule settings".to_owned(), details)
        }
        Edit::HeightMapStore { map } => (
            "Keep the machine's height map in the project".to_owned(),
            vec![reading("Grid", format!("{} × {}", map.columns, map.rows), "points")],
        ),
        Edit::ToolSetterFollow { reading: measured, .. } => (
            "Follow what the tool setter measured".to_owned(),
            vec![
                reading("Tool", format!("T{}", measured.tool), ""),
                reading("Offset", signed_mm(measured.offset), "mm"),
            ],
        ),
        Edit::AnchorsFollow { read, .. } => (
            "Follow the anchors read from the machine".to_owned(),
            read.anchors
                .first()
                .map(|first| {
                    reading(
                        "Table Origin",
                        format!("X{} Y{}", measurement(first.x), measurement(first.y)),
                        "mm",
                    )
                })
                .into_iter()
                .collect(),
        ),
        Edit::SetupsMachine { device } => {
            let profile = device
                .as_deref()
                .and_then(|device| state.libraries.profile_outline.as_deref()?.profile(device));
            plain(match profile {
                Some(profile) => format!("Set up the project for the machine “{}”", profile.name),
                None => "Set up the project for no machine".to_owned(),
            })
        }
        Edit::SavedPositionAdd { name, machine, .. } => {
            (format!("Save “{name}” as a position"), vec![reading("Machine", point_text(machine), "mm")])
        }
        Edit::SavedPositionRename { name, .. } => plain(format!("Rename a saved position to “{name}”")),
        Edit::SavedPositionRemove { .. } => plain("Remove a saved position".to_owned()),
        Edit::Command(_) => plain("Apply the changes of an import".to_owned()),
        Edit::Batch { edits } => {
            let details =
                edits.iter().map(|edit| reading("Change", describe_edit(edit, state).0, "")).collect();
            (format!("Make {} changes", edits.len()), details)
        }
    }
}
