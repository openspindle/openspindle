//! The setup inspector's Machine: the machine model a setup is on.

use openspindle_app::{AppState, Command, PrepareCmd};
use openspindle_ports::composition::Category;

use super::action;
use crate::vm::{ActionVm, SelectFieldVm};

/// The selected setup's machine: the Models library's machine models, choosing one sets the setup
/// up on it.
pub(super) fn machine_field(state: &AppState) -> SelectFieldVm {
    let plate = state.workspace.outline.selected_setup();
    let selected = plate.and_then(|plate| plate.assembly.machine_model.as_deref());
    let list = state.model_library.list.as_deref().unwrap_or_default();
    let options: Vec<(bool, ActionVm)> = list
        .iter()
        .filter(|listed| listed.model.categories.contains(&Category::Machine))
        .filter_map(|listed| {
            let plate = plate?;
            let choose = PrepareCmd::UseMachine { setup: plate.id.clone(), model: listed.model.id.clone() };
            Some((
                selected == Some(listed.model.id.as_str()),
                action(state, listed.name.clone(), Command::Prepare(choose)),
            ))
        })
        .collect();
    SelectFieldVm::marked("Machine", options).with_placeholder("Select Machine").refused_for(match plate {
        None => Some("Select a setup."),
        Some(_) => state.model_library.list.is_none().then_some("Loading models."),
    })
}
