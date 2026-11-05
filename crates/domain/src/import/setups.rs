//! The setup imported programs go to: the selected one, or one in place of the empty setup a new
//! project starts with, or a new one.

use crate::models::composition::Assembly;
use crate::setup::setup::{Setup, create_setup, new_assembly};

use super::context::{ImportContext, new_setup, setup_start};

/// Whether a setup is the empty placeholder a new project starts with.
pub fn is_empty_placeholder(plate: &Setup) -> bool {
    plate.example && plate.operations.is_empty()
}

/// What setups that replace the empty setup keep of it: its whole setup (the stock and where it
/// sits, the work origin, what is on its machine, its device and anchors) once stock is set up
/// there.
pub fn kept_setup(empty: &Setup) -> Option<&Assembly> {
    empty.stock().map(|_| &empty.assembly)
}

/// The setup operations start in place of the empty setup, with the setup it keeps
/// (`kept_setup`); adding it takes the empty setup's name along. Without stock there, it is a
/// new setup with the context's stock and placement.
fn replacement_setup(empty: &Setup, context: &ImportContext) -> Setup {
    match kept_setup(empty) {
        Some(setup) => create_setup(setup.clone(), Vec::new()),
        None => new_setup(context),
    }
}

/// The setup an operation goes to: the selected setup, else one in place of the empty setup, or a
/// new one. One in place of the empty setup keeps the stock set up there, else starts
/// without stock, as a new setup does; unless the operation needs no `stock`: then the
/// empty setup's assembly stays as it is, and a new setup has none. (The selected setup comes back
/// as a copy, where the returns it.)
pub fn target_setup(selected: Option<&Setup>, context: &ImportContext, stock: bool) -> Setup {
    if let Some(selected) = selected.filter(|plate| !plate.example) {
        return selected.clone();
    }
    if stock {
        return match selected {
            Some(selected) => replacement_setup(selected, context),
            None => new_setup(context),
        };
    }
    let setup = match selected {
        Some(selected) => selected.assembly.clone(),
        None => new_assembly(setup_start(None, &context.placement)),
    };
    create_setup(setup, Vec::new())
}
