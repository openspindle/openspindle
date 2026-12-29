//! Edits of a setup's occurrences (`Edit::Occurrence`): checked on the setup's assembly (`uses::with_use_edit`:
//! refused when it leaves the setup with something it cannot place), then made on the setup
//! (`WorkspaceCommand::SetupOccurrence`), with the Models library's model an occurrence added is of.

use openspindle_domain::models::composition::Model;
use openspindle_domain::setup::uses::{OccurrenceEdit, with_use_edit};
use openspindle_domain::workspace::workspace::{WorkspaceCommand, WorkspaceState};
use openspindle_ports::{Edit, Refusal, SetupId};

pub(super) fn command(edit: &Edit, state: &WorkspaceState) -> Option<Result<WorkspaceCommand, Refusal>> {
    let Edit::Occurrence { setup: plate, edit, model } = edit else { return None };
    Some(use_command(plate, edit, model.as_deref(), state))
}

fn use_command(
    plate: &SetupId,
    edit: &OccurrenceEdit,
    model: Option<&Model>,
    state: &WorkspaceState,
) -> Result<WorkspaceCommand, Refusal> {
    let held = state
        .setups
        .iter()
        .find(|held| held.id == plate.0)
        .ok_or_else(|| Refusal::new("That setup is no longer there."))?;
    with_use_edit(held, edit, model).map_err(Refusal::new)?;
    Ok(WorkspaceCommand::SetupOccurrence {
        setup_id: held.id.clone(),
        edit: Box::new(edit.clone()),
        model: model.cloned().map(Box::new),
    })
}
