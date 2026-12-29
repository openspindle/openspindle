//! The setup Add Setup adds: empty, without stock, on its machine definition's machine. Its ids
//! follow from the workspace's, so two outlines of one document hold the same setup.

use openspindle_domain::machines::catalog::STARTER;
use openspindle_domain::machines::definition::MachineDefinition;
use openspindle_domain::setup::composition::SetupModels;
use openspindle_domain::setup::setup::{AssemblyStart, Setup, create_setup, new_assembly};
use openspindle_domain::workspace::workspace::{WorkspaceState, setups_definition};

/// The next free setup id: "setup-N" from the setup count up.
fn next_id(state: &WorkspaceState) -> String {
    let taken = |id: &str| state.setups.iter().any(|plate| plate.id == id);
    (state.setups.len() + 1..)
        .map(|n| format!("setup-{n}"))
        .find(|id| !taken(id))
        .unwrap_or_else(|| format!("setup-{}", state.setups.len() + 1))
}

/// A new empty setup for `state` on the machine its setups are on (`setups_definition`); None without
/// setups, or on a machine no machine definition has.
pub(crate) fn new_setup(state: &WorkspaceState) -> Option<Setup> {
    Some(empty_setup(state, setups_definition(state)?))
}

/// A new empty setup for `state` on `kit`'s machine, without stock.
fn empty_setup(state: &WorkspaceState, kit: &'static MachineDefinition) -> Setup {
    let start = AssemblyStart { definition: kit, machine: None, stock: None, device_id: None };
    let setup = new_assembly(start);
    let models = SetupModels::of(&setup, &state.used_models);
    Setup { id: next_id(state), models, ..create_setup(setup, Vec::new()) }
}

/// The setup a new project starts with, on the machine a new project is set up on (`STARTER`).
pub(crate) fn starter_setup(state: &WorkspaceState) -> Setup {
    empty_setup(state, *STARTER)
}
