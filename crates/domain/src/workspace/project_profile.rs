//! The project's device.

use openspindle_machine_contract::Invalid;
use serde::{Deserialize, Serialize};

use crate::models::composition::Assembly;
use crate::primitives::validate_entity_id;

/// The project's device (its machine id), independent of local libraries; the machine model its
/// setups are on is each setup's. A new project's (`Default`) has no device: Workspace defaults.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProjectProfile {
    pub device_id: Option<String>,
}

impl ProjectProfile {
    pub fn validate(&self) -> Result<(), Invalid> {
        self.device_id.as_deref().map_or(Ok(()), validate_entity_id)
    }
}

/// A setup's assembly on the project's device, nothing else of it changed.
pub fn setup_on_project(setup: &Assembly, profile: &ProjectProfile) -> Assembly {
    Assembly { device_id: profile.device_id.clone(), ..setup.clone() }
}
