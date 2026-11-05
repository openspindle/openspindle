//! Probing: the outline says whether a setup can take a probing operation (its machine probes,
//! the tool library has a probe) and which strategies it offers.

use openspindle_ports::{Availability, Edit, FlowReason, SetupId};

use crate::state::AppState;

/// Whether Probing can open for `setup`.
pub(super) fn dialog(state: &AppState, plate: &SetupId) -> Availability {
    let outline = &state.workspace.outline;
    let Some(plate) = outline.setup(plate) else {
        return Availability::unavailable(FlowReason::NoSetupForProbing);
    };
    match &plate.probing.unavailable {
        Some(reason) => Availability::unavailable(reason.clone()),
        None => Availability::allowed(),
    }
}

/// Adding a probing operation: as the setup's offer of the strategy says; None for other edits.
pub(super) fn add(state: &AppState, edit: &Edit) -> Option<Availability> {
    let Edit::ProbingAdd { setup: plate, strategy, .. } = edit else { return None };
    let offer = state
        .workspace
        .outline
        .setup(plate)
        .and_then(|plate| plate.probing.strategies.iter().find(|offer| &offer.id == strategy));
    let reason = offer.and_then(|offer| offer.unavailable.clone());
    Some(match reason {
        Some(reason) => Availability::unavailable(reason),
        None => Availability::allowed(),
    })
}
