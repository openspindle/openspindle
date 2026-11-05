//! Where imported programs' new setups are set up: the project's machine, on the machine model a
//! setup already on it is on.

use std::sync::Arc;

use openspindle_domain::import::context::{ImportContext, SetupPlacement, import_context};
use openspindle_domain::machines::catalog::NO_DEFINITION;
use openspindle_domain::models::composition::Model;
use openspindle_domain::setup::machine::machine_model;
use openspindle_domain::workspace::workspace::{WorkspaceState, project_definition};
use openspindle_ports::HostError;

use crate::workspace::now_ms;

/// What importing sets new setups up from: the Models library's models, which a program's machine
/// and fixtures are found among by name.
#[derive(Clone, Debug, Default)]
pub(crate) struct ImportSetup {
    pub models: Arc<Vec<Model>>,
}

impl ImportSetup {
    pub fn of(models: Vec<Model>) -> Self {
        Self { models: Arc::new(models) }
    }

    /// The domain's import context for the project as it is now; refused where there is no
    /// machine to set new setups up on.
    pub fn context(&self, state: &WorkspaceState) -> Result<ImportContext, HostError> {
        import_context(state, project_placement(state), self.models.clone(), now_ms())
            .ok_or_else(|| HostError::Refused(NO_DEFINITION.to_owned()))
    }
}

/// New setups follow the project's machine: on the machine model a setup already on it is on, else
/// its machine definition's. On the project's machine (`project_definition`; none without one, or
/// for a machine no machine definition has).
fn project_placement(state: &WorkspaceState) -> Option<SetupPlacement> {
    let device = &state.project.profile.device_id;
    let kit = project_definition(state)?;
    let held = state.setups.iter().find(|plate| plate.assembly.device_id == *device).and_then(|plate| {
        let source = plate.source();
        machine_model(&plate.assembly, &source).cloned()
    });
    Some(SetupPlacement {
        definition: kit,
        machine: held.filter(|model| model.id != kit.machine.id),
        device_id: device.clone(),
    })
}
