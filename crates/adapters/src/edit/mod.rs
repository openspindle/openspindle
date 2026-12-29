//! The ports' `Edit`s as the domain's `WorkspaceCommand`s, one file per area. Typed payloads map
//! field by field; records and patches go through their JSON, which is the domain's own, and a
//! payload the domain cannot read refuses the edit ("That isn't a valid setup.").

use openspindle_domain::workspace::workspace::{WorkspaceCommand, WorkspaceState};
use openspindle_ports::{Edit, Refusal};
use serde::Serialize;
use serde::de::DeserializeOwned;

mod assembly;
mod fixture;
mod operation;
pub(crate) mod operation_params;
pub(crate) mod pcb;
pub(crate) mod rules;
pub(crate) mod saved_positions;
mod setup;
mod tools;
mod uses;

/// Why an edit this adapter does not map yet is refused.
pub(crate) const NOT_YET: &str = "Not available yet.";

/// The domain's command for an edit on `state`, or why there is none. Most map field by field;
/// a few (duplicating or moving an operation) are composed from the state.
pub(crate) fn command(edit: &Edit, state: &WorkspaceState) -> Result<WorkspaceCommand, Refusal> {
    let mapped = setup::command(edit)
        .or_else(|| operation::command(edit, state))
        .or_else(|| operation_params::command(edit, state))
        .or_else(|| assembly::command(edit))
        .or_else(|| uses::command(edit, state))
        .or_else(|| fixture::command(edit))
        .or_else(|| tools::command(edit))
        .or_else(|| rules::command(edit))
        .or_else(|| pcb::command(edit, state))
        .or_else(|| saved_positions::command(edit));
    if let Some(mapped) = mapped {
        return mapped;
    }
    match edit {
        Edit::Command(command) => Ok(command.as_ref().clone()),
        Edit::Batch { edits } => Ok(WorkspaceCommand::Batch {
            commands: edits.iter().map(|edit| command(edit, state)).collect::<Result<_, _>>()?,
        }),
        _ => Err(Refusal::new(NOT_YET)),
    }
}

/// The domain's value of `value`, through the JSON both share; `what` names it in the refusal.
pub(crate) fn domain<T: DeserializeOwned>(value: &impl Serialize, what: &str) -> Result<T, Refusal> {
    let json = serde_json::to_value(value).map_err(|error| invalid(what, &error))?;
    serde_json::from_value(json).map_err(|error| invalid(what, &error))
}

/// The domain's value of a record's JSON.
pub(crate) fn record<T: DeserializeOwned>(json: &serde_json::Value, what: &str) -> Result<T, Refusal> {
    T::deserialize(json).map_err(|error| invalid(what, &error))
}

fn invalid(what: &str, error: &serde_json::Error) -> Refusal {
    log::debug!("an edit's {what} does not read as the domain's: {error}");
    Refusal::new(format!("That isn't a valid {what}."))
}
