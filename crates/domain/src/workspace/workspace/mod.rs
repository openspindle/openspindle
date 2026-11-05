//! Everything the user works on, and the one writer that changes it.

use std::collections::BTreeMap;
use std::sync::Arc;

use openspindle_machine_contract::height_map::HeightMap;
use openspindle_rules::RuleSettings;
use serde::{Deserialize, Serialize};

use super::project_profile::ProjectProfile;
use super::saved_positions::SavedPosition;
use crate::machines::catalog::{definition_for_device_id, definition_for_setup};
use crate::machines::definition::MachineDefinition;
use crate::models::composition::Model;
use crate::models::model::{ModelId, ProjectModel};
use crate::setup::setup::Setup;
use crate::tools::tool::Tool;

mod apply;
mod command;
pub use apply::*;
pub use command::*;

/// The project the workspace holds: its name and file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceProject {
    pub name: String,
    pub file_name: String,
    pub profile: ProjectProfile,
}

/// Everything the user works on; derived data (compiled programs) is never stored here.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceState {
    /// Shared: a command replaces only the setups it changes, so states share the rest.
    pub setups: Vec<Arc<Setup>>,
    pub selected_setup_id: Option<String>,
    /// Shared across states until a command changes the library.
    pub tools: Arc<Vec<Tool>>,
    pub default_tool_id: Option<String>,
    pub project: WorkspaceProject,
    /// The models the project has of its own, by id: its part's, and its fixtures' once saved
    /// (`ModelRef::Project`). It may hold models nothing uses any longer: saving keeps only those
    /// in use.
    pub models: BTreeMap<ModelId, ProjectModel>,
    /// By device id.
    pub height_maps: BTreeMap<String, HeightMap>,
    /// How the project reports its rules, and their limits: only those it sets otherwise than
    /// the rules do by default; saved with the project. (Ordered by rule id, where JS keeps the
    /// order they were set in.)
    pub rule_settings: RuleSettings,
    /// Machine positions the project keeps under a name, in the order they were stored. Shared
    /// across states until a command changes them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub saved_positions: Vec<Arc<SavedPosition>>,
    /// The models its setups' occurrences are of besides the machine definitions' and its part's, as the project keeps
    /// them: the Models library's, which an edit of one there reaches (`models.put`), and those it
    /// came with that this computer's library has not. Shared across states until a command
    /// changes them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub used_models: Arc<Vec<Model>>,
}

type Outcome = Result<WorkspaceState, String>;

/// The machine definition of the machine a project is on: its device's, else that of the machine occurrence of its
/// selected setup, or else its first; None for a machine no machine definition has, or a project without a
/// device or setups.
pub fn project_definition(state: &WorkspaceState) -> Option<&'static MachineDefinition> {
    if let Some(device) = state.project.profile.device_id.as_deref() {
        return definition_for_device_id(device);
    }
    setups_definition(state)
}

/// The machine definition of the machine occurrence of a project's selected setup, else its first; None without setups,
/// or for a machine no machine definition has.
pub fn setups_definition(state: &WorkspaceState) -> Option<&'static MachineDefinition> {
    let selected = state.selected_setup_id.as_deref().and_then(|id| find_setup(state, id));
    definition_for_setup(selected.or_else(|| state.setups.first().map(|plate| &**plate))?)
}
