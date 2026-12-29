//! Storing what an interactive run found as a saved position of the project, and going back
//! to one on the device it was stored on.

use openspindle_ports::{
    Availability, Edit, FlowSubject, MachineCommand, MachineReason, OperationId, OperationOutline, Outline,
    PositionSource, SavedPositionId, SetupId,
};

use super::Core;
use crate::availability::availability;
use crate::command::{Command, MachineCmd};
use crate::state::{AppState, Flow, FlowOutcome};

impl Core {
    /// Go to on a saved position: its move, checked again, as this command's own origin sent
    /// it (the user's click, or an agent's approved request).
    pub(super) fn go_to_coordinate(&mut self, coordinate: &SavedPositionId) {
        let available = go_to_coordinate_availability(&self.state, coordinate);
        if !available.allowed {
            return self.refuse(available);
        }
        if let Some(command) = move_to_coordinate(&self.state, coordinate) {
            self.machine(MachineCmd::Command(command));
        }
    }
}

/// Whether Go to on `coordinate` can run now, failing closed: the project still has it, it was
/// stored on a known device, a device is connected and it is that one, then the move's own
/// availability (the machine's Move to entry, the request in flight, its travel).
pub(crate) fn go_to_coordinate_availability(state: &AppState, coordinate: &SavedPositionId) -> Availability {
    let outline = &state.workspace.outline;
    let Some(stored) = outline.saved_positions.iter().find(|item| item.id == *coordinate) else {
        return Availability::unavailable(MachineReason::SavedPositionGone);
    };
    let Some(device) = &stored.device else {
        return Availability::unavailable(MachineReason::SavedWithoutMachine);
    };
    let [x, y, _] = stored.machine;
    let command =
        Command::Machine(MachineCmd::Command(MachineCommand::MoveTo { x, y, z: None, approach: None }));
    let connected = state.machine.snapshot.connection.device.as_ref().map(|device| device.machine_id());
    match connected {
        None => match availability(state, &command) {
            refused if !refused.allowed => refused,
            _ => Availability::unavailable(MachineReason::ConnectFirst),
        },
        Some(connected) if connected != *device => {
            Availability::unavailable(MachineReason::SavedOnOtherMachine)
        }
        Some(_) => availability(state, &command),
    }
}

/// Up to the clearance height and over the coordinate's machine X and Y; coming down stays the
/// user's jog (a found corner is on the stock's edge).
fn move_to_coordinate(state: &AppState, coordinate: &SavedPositionId) -> Option<MachineCommand> {
    let stored = state.workspace.outline.saved_positions.iter().find(|item| item.id == *coordinate)?;
    let [x, y, _] = stored.machine;
    Some(MachineCommand::MoveTo { x, y, z: None, approach: None })
}

/// The measurement a finished run of `flow` keeps: what it found, under the name the flow was
/// given, else its operation's or its title. None without a result.
pub(crate) fn stored(state: &AppState, flow: &Flow, outcome: &FlowOutcome) -> Option<Edit> {
    let machine = outcome.work_offset?;
    let given = flow.store_as.as_deref().map(str::trim).filter(|name| !name.is_empty());
    let (plate, operation) = match &flow.subject {
        FlowSubject::Operation { setup: plate, operation } => (plate, Some(operation)),
        FlowSubject::Strategy { setup: plate, .. } => (plate, None),
    };
    let held = operation.and_then(|id| operation_of(state, plate, id)).map(|item| item.name.as_str());
    let name = given.or(held).unwrap_or(&flow.spec.title);
    Some(measurement(state, name, machine, plate, operation.cloned()))
}

/// The measurement a job's probing keeps: what operation `operation` of setup `plate` found, at
/// machine X and Y `at`, its Z the work offset's. None where the operation is gone or the machine
/// reports no work offset.
pub(crate) fn found_in_job(
    state: &AppState,
    plate: &SetupId,
    operation: &OperationId,
    [x, y]: [f64; 2],
) -> Option<Edit> {
    let name = operation_of(state, plate, operation)?.name.clone();
    let telemetry = state.machine.snapshot.telemetry.as_ref()?;
    let z = telemetry.work_origin?.z;
    Some(measurement(state, &name, [x, y, z], plate, Some(operation.clone())))
}

/// Operation `id` of setup `plate`.
fn operation_of<'a>(state: &'a AppState, plate: &SetupId, id: &OperationId) -> Option<&'a OperationOutline> {
    state.workspace.outline.setup(plate)?.operations.iter().find(|item| item.id == *id)
}

/// A probed measurement, as the next free `position-<n>`, taken on the connected machine.
fn measurement(
    state: &AppState,
    name: &str,
    machine: [f64; 3],
    plate: &SetupId,
    operation: Option<OperationId>,
) -> Edit {
    Edit::SavedPositionAdd {
        position: next_id(&state.workspace.outline),
        name: name.to_owned(),
        machine,
        device: state.machine.snapshot.connection.device.as_ref().map(|device| device.machine_id()),
        source: PositionSource::Probed { setup: plate.clone(), operation },
    }
}

/// `position-<n>`, the lowest `n` no coordinate of the project has.
fn next_id(outline: &Outline) -> SavedPositionId {
    let taken = |id: &str| outline.saved_positions.iter().any(|coordinate| coordinate.id.as_str() == id);
    let n = (1..=outline.saved_positions.len() + 1)
        .find(|n| !taken(&format!("position-{n}")))
        .unwrap_or(outline.saved_positions.len() + 1);
    SavedPositionId::new(format!("position-{n}"))
}
