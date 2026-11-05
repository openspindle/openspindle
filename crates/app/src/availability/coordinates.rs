//! The Position card's dialogs: Set work offset once there is a setup, Zero as the machine's.

use openspindle_ports::{Availability, Axis, MachineCommand, ProjectReason};

use crate::command::MachineCmd;
use crate::state::AppState;

/// Set work offset's dialog: a setup to set from, then as the machine's SetWorkOffset.
pub(super) fn set_work_offset_dialog(state: &AppState) -> Availability {
    if state.workspace.outline.setups.is_empty() {
        return Availability::unavailable(ProjectReason::AddSetupFirst);
    }
    let set = MachineCommand::SetWorkOffset { x: 0.0, y: 0.0, z: None };
    super::machine(state, &MachineCmd::Command(set))
}

/// Zero's question: as the machine's Zero of `axes`.
pub(super) fn zero_dialog(state: &AppState, axes: &[Axis]) -> Availability {
    super::machine(state, &MachineCmd::Command(MachineCommand::Zero { axes: axes.to_vec() }))
}
