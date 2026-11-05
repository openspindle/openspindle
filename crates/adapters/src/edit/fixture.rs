//! Edits that set setups up on a machine model and from the Models library: one setup on a machine
//! model (`setup.machine`), the project's machine for every setup (`setups.machine`), and models
//! edited in the library reaching the project's (`models.put`).

use openspindle_domain::workspace::workspace::WorkspaceCommand;
use openspindle_ports::{Edit, Refusal};

pub(super) fn command(edit: &Edit) -> Option<Result<WorkspaceCommand, Refusal>> {
    Some(match edit {
        Edit::SetupMachine { setup: plate, model } => {
            Ok(WorkspaceCommand::SetupMachine { setup_id: plate.0.clone(), model: model.clone() })
        }
        Edit::SetupsMachine { device } => Ok(WorkspaceCommand::SetupsMachine { device_id: device.clone() }),
        Edit::ModelsPut { models } => Ok(WorkspaceCommand::ModelsPut { models: models.clone() }),
        _ => return None,
    })
}
