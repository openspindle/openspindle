//! Whether a command can be dispatched now, and why not: one function over the state, which
//! `Core` and the presentation both call. Each feature's rules are in a file of its own; handlers
//! reached without a command call the same rules.

use std::sync::Arc;

use openspindle_ports::{
    Availability, AvailabilityKey, Edit, FlowReason, MachineCommand, MachineReason, ProjectReason, Reason,
    ToolpathData,
};

use crate::app_core::checklist::run_checklist;
use crate::command::{
    ArrangeTool, Command, DeviceCmd, Dialog, DocumentSubject, HelpCmd, ImportCmd, MachineCmd, ModelCmd, Page,
    PcbCmd, PlaybackCmd, PrepareCmd, ProjectCmd, ReportCmd, ShellCmd, ToolsCmd, UnsavedChoice,
};
use crate::playback::PlanTiming;
use crate::state::{AppState, Slot, TaskRecord, TaskStatus, Work};

pub(crate) mod anchors;
pub(crate) mod arrange;
pub(crate) mod configuration;
mod connect;
mod coordinates;
mod files;
pub(crate) mod fusion;
mod height_map;
mod models;
mod operation;

pub(crate) mod pcb;
mod probing;
mod reports;
pub(crate) mod tools;

use files::dialog_hides_stop;
pub(crate) use files::{FILE_DIALOG_DURING_JOB, file_dialog};

/// Whether `cmd` can be dispatched in `state`, and why not.
///
/// Machine commands follow the machine snapshot's entry (the app never runs machine rules); the
/// app adds only what the snapshot cannot know, such as a request still unanswered or a read
/// already under way. Run also needs every check of the run checklist to pass. Stop is available
/// whenever the machine may be moving (`stop_availability`) and is then sent at once, before
/// anything else. Every refusal says why.
pub fn availability(state: &AppState, cmd: &Command) -> Availability {
    if matches!(cmd, Command::Machine(MachineCmd::Stop)) {
        return stop_availability(state);
    }
    if let Some(underway) = state.work.first(&work_of(cmd)) {
        return match underway.command.as_ref().is_none_or(|asked| asked == cmd) {
            true => Availability::pending(underway.doing.clone()),
            false => Availability::unavailable(underway.doing.clone()),
        };
    }
    let available = rules(state, cmd);
    // A command whose task still runs is pending, for its rules' reason (else its task's label):
    // it is not sent twice.
    match running(state, cmd) {
        Some(task) => {
            Availability::pending(available.reason.unwrap_or_else(|| format!("{}…", task.label).into()))
        }
        None => available,
    }
}

/// The task `cmd` started that still runs, if any: one of the same request, confirmed or not.
pub fn running<'a>(state: &'a AppState, cmd: &Command) -> Option<&'a TaskRecord> {
    let started = |task: &&TaskRecord| {
        task.status == TaskStatus::Running
            && task.command.as_ref().is_some_and(|asked| same_request(asked, cmd))
    };
    state.tasks.iter().rev().find(started)
}

/// Whether `a` and `b` ask for the same thing, whether either is confirmed.
fn same_request(a: &Command, b: &Command) -> bool {
    use MachineCmd::{Connect, Disconnect, Reset};
    match (a, b) {
        (Command::Machine(Reset { .. }), Command::Machine(Reset { .. }))
        | (Command::Machine(Disconnect(_)), Command::Machine(Disconnect(_))) => true,
        (Command::Machine(Connect(a)), Command::Machine(Connect(b))) => {
            (a.host == b.host) && a.port == b.port
        }
        (a, b) => a == b,
    }
}

/// `cmd`'s own rules, before what is under way for it.
fn rules(state: &AppState, cmd: &Command) -> Availability {
    let workspace = &state.workspace;
    match cmd {
        Command::Shell(ShellCmd::Unsaved(UnsavedChoice::Save(None)))
            if workspace.file.is_none() && dialog_hides_stop(state) =>
        {
            Availability::unavailable(FILE_DIALOG_DURING_JOB)
        }
        Command::Shell(ShellCmd::OpenDialog(dialog)) => open_dialog(state, dialog),
        Command::Shell(ShellCmd::SetPage(Page::Document(id)) | ShellCmd::CloseDocument(id))
            if state.shell.document(*id).is_none() =>
        {
            Availability::unavailable(ProjectReason::DocumentNotOpen)
        }
        // Closing the project's document replaces the project, as New does.
        Command::Shell(ShellCmd::CloseDocument(_)) => availability(state, &Command::Project(ProjectCmd::New)),
        Command::Shell(_) | Command::View(_) => Availability::allowed(),
        Command::Project(_) if workspace.file_dialog => {
            Availability::unavailable(ProjectReason::FileDialogOpen)
        }
        Command::Project(_) if state.work.is(&Work::OpenProject) => {
            Availability::unavailable(ProjectReason::Opening)
        }
        Command::Project(_) if state.work.is(&Work::SaveProject) => {
            Availability::unavailable(ProjectReason::Saving)
        }
        // A model is kept in the Models library as it is changed: there is nothing to save.
        Command::Project(ProjectCmd::Save | ProjectCmd::SaveAs(_)) if front_is_model(state) => {
            Availability::unavailable(ProjectReason::ModelKept)
        }
        Command::Project(cmd) if asks_file(state, cmd) && dialog_hides_stop(state) => {
            Availability::unavailable(FILE_DIALOG_DURING_JOB)
        }
        Command::Project(_) => Availability::allowed(),
        Command::Edit(_) | Command::Undo | Command::UndoStep(_) | Command::Redo
            if state.work.is(&Work::OpenProject) =>
        {
            Availability::unavailable(ProjectReason::Opening)
        }
        Command::Edit(edit) => edit_availability(state, edit),
        Command::Undo if !workspace.history.can_undo() => {
            Availability::unavailable(ProjectReason::NothingToUndo)
        }
        Command::Redo if !workspace.history.can_redo() => {
            Availability::unavailable(ProjectReason::NothingToRedo)
        }
        Command::Undo | Command::Redo => Availability::allowed(),
        Command::UndoStep(step) => match workspace.history.undo_step() {
            Some(latest) if latest.id == *step => Availability::allowed(),
            _ if workspace.history.holds(*step) => Availability::unavailable(ProjectReason::NewerChanges),
            _ => Availability::unavailable(ProjectReason::NothingToUndo),
        },
        Command::Machine(cmd) => machine(state, cmd),
        Command::Playback(PlaybackCmd::Pause | PlaybackCmd::Speed(_)) => Availability::allowed(),
        Command::Playback(cmd) => match playable(state) {
            // Nothing to show along the program: the scrubber and Play have no line to go to.
            Ok((data, _))
                if data.kind.is_empty() && matches!(cmd, PlaybackCmd::SeekLine(_) | PlaybackCmd::Toggle) =>
            {
                Availability::unavailable(ProjectReason::NoLinesRun)
            }
            Ok(_) => Availability::allowed(),
            Err(reason) => Availability::unavailable(reason),
        },
        Command::Device(DeviceCmd::CameraStart) => camera(state),
        Command::Device(
            cmd @ (DeviceCmd::AnchorsEdit(_) | DeviceCmd::AnchorDraft { .. } | DeviceCmd::ProbeAnchor),
        ) => anchors::editing(state, cmd).unwrap_or_else(Availability::allowed),
        Command::Prepare(PrepareCmd::ReadSetupAnchors(_)) => read_setup_anchors(state),
        Command::Prepare(PrepareCmd::GoToCoordinate(coordinate)) => {
            crate::app_core::go_to_coordinate_availability(state, coordinate)
        }
        Command::Prepare(cmd @ (PrepareCmd::Pick(Some(_)) | PrepareCmd::PickAt { .. })) => {
            crate::app_core::picking_availability(state, cmd)
        }
        Command::Prepare(PrepareCmd::Arrange(ArrangeTool::Move)) => arrange::move_tool(state),
        Command::Flow(cmd) => crate::app_core::flow_availability(state, cmd),
        Command::Pcb(pcb) => then_file_dialog(state, cmd, pcb::pcb_command(state, pcb)),
        Command::Model(ModelCmd::Add(_)) => then_file_dialog(state, cmd, models::add_model(state)),
        Command::Model(_) => then_file_dialog(state, cmd, Availability::allowed()),
        Command::Material(_) => Availability::allowed(),
        Command::Import(import) => match fusion::command(state, import) {
            Some(fusion) => fusion,
            None => then_file_dialog(state, cmd, Availability::allowed()),
        },
        Command::Tools(tools) => then_file_dialog(state, cmd, tools::command(state, tools)),
        Command::Report(ReportCmd::Send(id)) => reports::send(state, id),
        cmd if opens_file_dialog(cmd) => file_dialog(state),
        Command::Prepare(_)
        | Command::Job(_)
        | Command::Device(_)
        | Command::Help(_)
        | Command::Report(_) => Availability::allowed(),
    }
}

/// The background work `cmd` starts: while any of it is under way, `cmd` is pending when it
/// asked for it (or when the app started it itself), else refused for what it is doing.
fn work_of(cmd: &Command) -> Vec<Work> {
    let work = match cmd {
        Command::Project(ProjectCmd::Open(_) | ProjectCmd::New) => Work::OpenProject,
        Command::Project(ProjectCmd::Save | ProjectCmd::SaveAs(_)) => Work::SaveProject,
        Command::Import(ImportCmd::Files(_) | ImportCmd::Drop(_) | ImportCmd::FusionUpdate { .. }) => {
            Work::Import
        }
        Command::Import(ImportCmd::FusionImportDocument(_)) => Work::FusionSendDocument,
        Command::Import(ImportCmd::FusionRefresh) => Work::FusionDocuments,
        Command::Import(ImportCmd::FusionPair { .. }) => Work::FusionPair,
        _ => return Vec::new(),
    };
    vec![work]
}

/// Opening a dialog whose work the machine or the project must allow: as that work is.
fn open_dialog(state: &AppState, dialog: &Dialog) -> Availability {
    match dialog {
        Dialog::Connect => connect::open_dialog(state),
        Dialog::SetWorkOffset => coordinates::set_work_offset_dialog(state),
        Dialog::ConfirmZero(axes) => coordinates::zero_dialog(state, axes),
        Dialog::WriteAnchors(request) => anchors::write_dialog(state, request),
        Dialog::SaveAsAnchor { .. } => anchors::save_as_dialog(state),
        Dialog::Probing(plate) => probing::dialog(state, plate),
        Dialog::Fusion => fusion::open_dialog(state),
        _ => Availability::allowed(),
    }
}

/// An edit the project allows: the rules of the feature it edits, where it has any.
fn edit_availability(state: &AppState, edit: &Edit) -> Availability {
    pcb::pcb_edit(state, edit)
        .or_else(|| probing::add(state, edit))
        .or_else(|| operation::param(state, edit))
        .unwrap_or_else(Availability::allowed)
}

/// `first`, then, for a command that opens a file dialog, whether one may open now.
fn then_file_dialog(state: &AppState, cmd: &Command, first: Availability) -> Availability {
    if !first.allowed || !opens_file_dialog(cmd) {
        return first;
    }
    file_dialog(state)
}

/// Whether the camera's stream can start: a machine with a camera is connected.
fn camera(state: &AppState) -> Availability {
    let snapshot = &state.machine.snapshot;
    if snapshot.connection.device.is_none() {
        return Availability::unavailable("Camera offline");
    }
    match snapshot.features.as_ref().is_some_and(|features| features.camera) {
        true => Availability::allowed(),
        false => Availability::unavailable("Camera unavailable"),
    }
}

/// Whether a command of the parity families opens a file dialog: one without a path.
fn opens_file_dialog(cmd: &Command) -> bool {
    matches!(
        cmd,
        Command::Import(ImportCmd::Files(None) | ImportCmd::PartModel { path: None, .. })
            | Command::Model(ModelCmd::Add(None) | ModelCmd::Mesh { path: None, .. })
            | Command::Pcb(
                PcbCmd::Files { paths: None, .. }
                    | PcbCmd::Kicad { .. }
                    | PcbCmd::Replace { path: None, .. }
                    | PcbCmd::ChooseExecutable
            )
            | Command::Help(HelpCmd::ExportProtocolTrace(None) | HelpCmd::ExportLog(None))
            | Command::Tools(ToolsCmd::Import(None) | ToolsCmd::Export(None))
    )
}

/// Whether `cmd` opens a file dialog.
fn asks_file(state: &AppState, cmd: &ProjectCmd) -> bool {
    match cmd {
        ProjectCmd::Open(None) | ProjectCmd::SaveAs(None) => true,
        ProjectCmd::Save => state.workspace.file.is_none(),
        ProjectCmd::New | ProjectCmd::Open(Some(_)) | ProjectCmd::SaveAs(Some(_)) => false,
    }
}

fn machine(state: &AppState, cmd: &MachineCmd) -> Availability {
    let snapshot = &state.machine.snapshot;
    match cmd {
        MachineCmd::Stop => Availability::allowed(),
        MachineCmd::Command(command) => {
            let machine =
                after_in_flight(state, snapshot.availability_of(AvailabilityKey::from(command.kind())));
            within_command_travel(state, command, machine)
        }
        MachineCmd::ConsoleLine(line) => {
            let machine = after_in_flight(state, snapshot.availability_of(AvailabilityKey::Console));
            match (machine.allowed, state.machine.console_rules.refusal(snapshot, line.trim())) {
                (true, Some(reason)) => Availability::unavailable(reason),
                _ => machine,
            }
        }
        MachineCmd::Reset { .. } => after_in_flight(state, snapshot.availability_of(AvailabilityKey::Reset)),
        MachineCmd::Run => {
            // Every check of the run checklist passes first, as its first blocker words it: the
            // device, the program's own, and the machine's Run entry among them.
            if let Some(blocker) = run_checklist(state).blocker {
                return Availability::unavailable(blocker);
            }
            let machine = after_in_flight(state, snapshot.availability_of(AvailabilityKey::Run));
            if !machine.allowed {
                return machine;
            }
            match playable(state) {
                Ok(_) => machine,
                Err(reason) => Availability::unavailable(reason),
            }
        }
        MachineCmd::ReadAnchors if snapshot.anchors.reading || state.anchors.reading => {
            Availability::pending(MachineReason::ReadingAnchors)
        }
        MachineCmd::ReadAnchors => snapshot.availability_of(AvailabilityKey::ReadAnchors),
        MachineCmd::ReadHeightMap => height_map::read(state),
        MachineCmd::ReadSwitches => snapshot.availability_of(AvailabilityKey::ReadSwitches),
        MachineCmd::ReadConfiguration => configuration::read(state),
        MachineCmd::WriteAnchors(request) => anchors::write(state, request),
        MachineCmd::WriteConfiguration(request) => configuration::write(state, request),
        // The contract has no entry for it: the controller clears only a job that has ended.
        MachineCmd::DismissJob => match &snapshot.job {
            Some(job) if job.phase.is_terminal() => Availability::allowed(),
            Some(_) => Availability::unavailable(MachineReason::JobStillRunning),
            None => Availability::unavailable(MachineReason::NoJobToDismiss),
        },
        MachineCmd::Discover if state.machine.discovering => Availability::pending(MachineReason::Searching),
        MachineCmd::Connect(request) => connect::connect(state, request),
        MachineCmd::Discover | MachineCmd::Disconnect(_) => Availability::allowed(),
    }
}

/// `machine`, then refused where the command moves to a position outside the machine's travel.
fn within_command_travel(state: &AppState, command: &MachineCommand, machine: Availability) -> Availability {
    match command {
        MachineCommand::MoveTo { x, y, z, .. } if machine.allowed => within_travel(state, [*x, *y], *z),
        MachineCommand::ProbeTouch { from, to, .. } if machine.allowed => {
            let from = within_travel(state, [from[0], from[1]], Some(from[2]));
            match from.allowed {
                true => within_travel(state, [to[0], to[1]], Some(to[2])),
                false => from,
            }
        }
        _ => machine,
    }
}

/// A machine command's availability as the machine and its travel decide it, without the
/// in-flight gate: for the next move of a run that holds the gate for all of its moves (an
/// interactive inspection's), which nothing else may send meanwhile.
pub(crate) fn command_in_run(state: &AppState, command: &MachineCommand) -> Availability {
    let machine = state.machine.snapshot.availability_of(AvailabilityKey::from(command.kind()));
    within_command_travel(state, command, machine)
}

/// A setup's Read anchors fix: as Read anchors is, then not while one is under way.
fn read_setup_anchors(state: &AppState) -> Availability {
    let read = machine(state, &MachineCmd::ReadAnchors);
    if read.allowed && state.setup.anchors_read.is_some() {
        return Availability::pending(MachineReason::ReadingAnchors);
    }
    read
}

/// `machine`, the snapshot's own answer (whose reason wins), else refused while another machine
/// request is unanswered: the snapshot lags behind what was just sent.
/// Stop, as the machine's own rule says (`machine/stop-needed`: something to stop), and always
/// while a command the app sent to a connected machine is unanswered.
fn stop_availability(state: &AppState) -> Availability {
    let snapshot = &state.machine.snapshot;
    match state.machine.in_flight.is_some() && snapshot.is_connected() {
        true => Availability::allowed(),
        false => snapshot.availability_of(AvailabilityKey::Stop),
    }
}

fn after_in_flight(state: &AppState, machine: Availability) -> Availability {
    match &state.machine.in_flight {
        Some((_, label)) if machine.allowed => {
            Availability::unavailable(MachineReason::WaitFor { task: label.to_string() })
        }
        _ => machine,
    }
}

/// Whether a move to machine `x`, `y` (and `z`) ends inside the machine's travel, as its
/// controller holds it (`outside_limits`): refused when the machine declares no travel.
fn within_travel(state: &AppState, [x, y]: [f64; 2], z: Option<f64>) -> Availability {
    let Some(travel) = state.machine.snapshot.limits.and_then(|limits| limits.travel) else {
        return Availability::unavailable(MachineReason::NoTravel);
    };
    match travel.holds(0, x) && travel.holds(1, y) && z.is_none_or(|z| travel.holds(2, z)) {
        true => Availability::allowed(),
        false => Availability::unavailable(MachineReason::OutsideTravel),
    }
}

/// The selected setup's ready program and its timing, or why there is none.
pub(crate) fn playable(state: &AppState) -> Result<(Arc<ToolpathData>, Arc<PlanTiming>), Reason> {
    let Some(slot) = state.selected_toolpath() else {
        return Err(if state.workspace.outline.selected.is_none() {
            ProjectReason::SelectSetupFirst.into()
        } else {
            ProjectReason::NothingToMachine.into()
        });
    };
    match (&slot.slot, &slot.timing) {
        (Slot::Ready(data), Some(timing)) => Ok((data.clone(), timing.clone())),
        (Slot::Failed(error), _) => Err(error.clone().into()),
        _ => Err(FlowReason::Preparing.into()),
    }
}

/// Whether the page in front is a model's document.
fn front_is_model(state: &AppState) -> bool {
    let Page::Document(id) = state.shell.page else { return false };
    state.shell.document(id).is_some_and(|document| matches!(document.subject, DocumentSubject::Model(_)))
}
