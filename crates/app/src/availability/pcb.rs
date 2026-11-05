//! PCB editing: nothing while a job runs, one read of the dialog's files and one of an
//! operation's file at a time, and pcb2gcode's setting not while it is being checked.

use openspindle_ports::{Availability, Edit, OperationId, PcbReason};

use crate::command::PcbCmd;
use crate::state::AppState;

pub(crate) const JOB_ACTIVE: PcbReason = PcbReason::JobActive;

/// Whether PCB operations can be added or changed now: not while a job runs.
pub fn pcb_editing(state: &AppState) -> Availability {
    match state.machine.snapshot.job_active() {
        true => Availability::unavailable(JOB_ACTIVE),
        false => Availability::allowed(),
    }
}

/// Whether the PCB operation can be changed now: as PCB editing, and not while its file is read.
pub fn pcb_operation_editable(state: &AppState, operation: &OperationId) -> Availability {
    let editing = pcb_editing(state);
    if !editing.allowed {
        return editing;
    }
    match state.pcb.reading_source.as_ref() == Some(operation) {
        true => Availability::unavailable(PcbReason::FileBeingRead),
        false => Availability::allowed(),
    }
}

pub(crate) fn pcb_command(state: &AppState, cmd: &PcbCmd) -> Availability {
    match cmd {
        PcbCmd::Files { .. } | PcbCmd::Kicad { .. } => {
            let editing = pcb_editing(state);
            match editing.allowed && state.pcb.reading {
                true => Availability::pending(PcbReason::ReadingFiles),
                false => editing,
            }
        }
        PcbCmd::Replace { operation, .. } | PcbCmd::UpdateLinked { operation, .. } => {
            let editing = pcb_editing(state);
            if !editing.allowed {
                return editing;
            }
            match &state.pcb.reading_source {
                Some(reading) if reading == operation => Availability::pending(PcbReason::ReadingFile),
                Some(_) => Availability::unavailable(PcbReason::AFileBeingRead),
                None => Availability::allowed(),
            }
        }
        PcbCmd::Convert => pcb_editing(state),
        PcbCmd::ChooseTool { operation, .. } => pcb_operation_editable(state, operation),
        PcbCmd::CheckAgain => match state.pcb.checking {
            true => Availability::pending(PcbReason::CheckingPcb2gcode),
            false => Availability::allowed(),
        },
        PcbCmd::ChooseExecutable | PcbCmd::SetExecutable(_) => match state.pcb.checking {
            true => Availability::unavailable("pcb2gcode is being checked."),
            false => Availability::allowed(),
        },
        PcbCmd::Cancel => Availability::allowed(),
    }
}

/// The PCB edits' rules: a PCB operation's change as the operation allows, and adding PCB
/// operations as PCB editing does; None for other edits. A generated program is never refused.
pub(crate) fn pcb_edit(state: &AppState, edit: &Edit) -> Option<Availability> {
    match edit {
        Edit::PcbSet { operation, .. } => Some(pcb_operation_editable(state, operation)),
        Edit::PcbAdd { .. } => Some(pcb_editing(state)),
        _ => None,
    }
}
