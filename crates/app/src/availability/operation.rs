//! An operation's parameters: as the outline's row says, locked or with a choice unavailable.

use openspindle_ports::{Availability, Edit, ParamIssue, ParamIssueKind, ParamValue};

use crate::state::AppState;

/// Setting an operation's parameter: refused while its row is locked, or for a choice the row
/// marks unavailable; None for other edits.
pub(super) fn param(state: &AppState, edit: &Edit) -> Option<Availability> {
    let Edit::OperationParam { setup: plate, operation, key, value, .. } = edit else { return None };
    let row = state
        .workspace
        .outline
        .setup(plate)
        .and_then(|plate| plate.operations.iter().find(|candidate| &candidate.id == operation))
        .and_then(|operation| operation.params.iter().find(|row| &row.key == key));
    let Some(row) = row else { return Some(Availability::allowed()) };
    if let Some(reason) = &row.locked {
        let locked = ParamIssueKind::Locked { reason: reason.clone() };
        return Some(Availability::unavailable(ParamIssue { key: key.clone(), kind: locked }));
    }
    let unavailable = match value {
        ParamValue::Choice(chosen) => row
            .choices
            .iter()
            .find(|choice| &choice.value == chosen)
            .and_then(|choice| choice.unavailable.clone()),
        _ => None,
    };
    Some(match unavailable {
        Some(reason) => Availability::unavailable(reason),
        None => Availability::allowed(),
    })
}
