//! File dialogs: one at a time, and none while a job runs where the dialog would cover Stop.

use openspindle_ports::Availability;
use openspindle_ports::ProjectReason;

use crate::state::AppState;

/// Why a file dialog is not opened while a job runs, where the dialog would cover Stop
/// (`AppState::dialogs_hide_stop`).
pub(crate) const FILE_DIALOG_DURING_JOB: ProjectReason = ProjectReason::FileDialogDuringJob;

/// Whether a file dialog opened now would hide Stop during an active job.
pub(super) fn dialog_hides_stop(state: &AppState) -> bool {
    state.dialogs_hide_stop && state.machine.snapshot.job_active()
}

/// Whether a file dialog may open now: not while one is open, nor while it would hide Stop.
pub(crate) fn file_dialog(state: &AppState) -> Availability {
    if state.workspace.file_dialog {
        return Availability::unavailable(ProjectReason::FileDialogOpen);
    }
    match dialog_hides_stop(state) {
        true => Availability::unavailable(FILE_DIALOG_DURING_JOB),
        false => Availability::allowed(),
    }
}
