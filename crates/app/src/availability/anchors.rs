//! The machine's anchors: editing them once they are read, writing a change as the machine
//! allows, one write at a time, and Probe anchor where the workspace can make its setup.

use openspindle_ports::{
    AnchorPosition, Availability, AvailabilityKey, MachineAnchor, MachineReason, Outline, Reason,
    WriteAnchorsRequest,
};

use crate::command::DeviceCmd;
use crate::state::AppState;

const WRITING: MachineReason = MachineReason::WaitAnchorsWritten;

/// One machine coordinate a write changes, to the micrometre.
#[derive(Clone, Debug, PartialEq)]
pub struct AnchorChange {
    /// The anchor's name.
    pub anchor: String,
    /// "X" or "Y".
    pub axis: &'static str,
    pub from: f64,
    pub to: f64,
}

/// Each machine coordinate of the `live` anchors that `moved` changes, to the micrometre, in
/// the anchors' order.
pub fn anchor_changes(live: &[MachineAnchor], moved: &[AnchorPosition]) -> Vec<AnchorChange> {
    let mut changes = Vec::new();
    for anchor in live {
        let Some(next) = moved.iter().find(|position| position.id == anchor.id) else {
            continue;
        };
        for (axis, from, to) in [("X", anchor.x, next.x), ("Y", anchor.y, next.y)] {
            if micrometre(from) != micrometre(to) {
                changes.push(AnchorChange { anchor: anchor.name.clone(), axis, from, to });
            }
        }
    }
    changes
}

/// The ids of the machine models the setups of the machine `device` (its machine id) are on, which
/// reads of its anchors go into: the setups on it, and those on none while the project is for it or
/// for none. Each once, in the setups' order.
pub fn device_machine_models<'a>(outline: &'a Outline, device: &str) -> Vec<&'a str> {
    let project = outline.project_device.as_deref();
    let ours = project.is_none_or(|project| project == device);
    let mut models: Vec<&str> = Vec::new();
    for plate in &outline.setups {
        let on = plate.assembly.device_id.as_deref();
        if on != Some(device) && !(on.is_none() && ours) {
            continue;
        }
        if let Some(model) = plate.assembly.machine_model.as_deref()
            && !models.contains(&model)
        {
            models.push(model);
        }
    }
    models
}

/// To the micrometre, as anchors are stored.
fn micrometre(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}

/// The machine's own answer to a write.
fn machine(state: &AppState) -> Availability {
    super::after_in_flight(state, state.machine.snapshot.availability_of(AvailabilityKey::WriteAnchors))
}

/// Edit, its drafts and Probe anchor; None for the device's other commands.
pub(crate) fn editing(state: &AppState, cmd: &DeviceCmd) -> Option<Availability> {
    let anchors = &state.anchors;
    let available = match cmd {
        DeviceCmd::AnchorsEdit(true) => {
            let machine = machine(state);
            if !machine.allowed {
                return Some(machine);
            }
            if state.machine.snapshot.anchors.value.is_none() {
                return Some(Availability::unavailable(MachineReason::ReadAnchorsFirst));
            }
            match anchors.editing.is_some() {
                true => Availability::unavailable(MachineReason::AnchorsEditing),
                false => Availability::allowed(),
            }
        }
        DeviceCmd::AnchorsEdit(false) => match anchors.writing {
            true => Availability::unavailable(WRITING),
            false => Availability::allowed(),
        },
        DeviceCmd::AnchorDraft { .. } => match (anchors.writing, anchors.editing.is_some()) {
            (true, _) => Availability::unavailable(WRITING),
            (false, false) => Availability::unavailable(MachineReason::EditAnchorsFirst),
            (false, true) => Availability::allowed(),
        },
        DeviceCmd::ProbeAnchor => match &state.workspace.outline.probe_anchor {
            Some(probe) if probe.setup.is_some() => Availability::allowed(),
            Some(probe) => {
                let reason = probe.reason.clone().filter(|reason| !reason.is_empty());
                Availability::unavailable(
                    reason.map_or(MachineReason::ProbeAnchorUnavailable.into(), Reason::from),
                )
            }
            None => Availability::unavailable(MachineReason::NoProjectForAnchor),
        },
        _ => return None,
    };
    Some(available)
}

/// Whether `request` can be written now: as the machine allows, not while another write runs,
/// and only when it changes something.
pub(crate) fn write(state: &AppState, request: &WriteAnchorsRequest) -> Availability {
    if state.anchors.writing {
        return Availability::pending(MachineReason::WritingAnchors);
    }
    let machine = machine(state);
    if !machine.allowed {
        return machine;
    }
    // Without a read there is nothing to compare with.
    let Some(live) = &state.machine.snapshot.anchors.value else { return Availability::allowed() };
    match anchor_changes(&live.anchors, &request.anchors).is_empty() {
        true => Availability::unavailable(MachineReason::AnchorsUnchanged),
        false => Availability::allowed(),
    }
}

/// The write's confirmation opens as the write would go.
pub(super) fn write_dialog(state: &AppState, request: &WriteAnchorsRequest) -> Availability {
    write(state, request)
}

/// Save as anchor's dialog: not while a write runs, then as the machine allows a write.
pub(super) fn save_as_dialog(state: &AppState) -> Availability {
    match state.anchors.writing {
        true => Availability::unavailable(WRITING),
        false => machine(state),
    }
}
