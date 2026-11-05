//! The Models library: one add at a time.

use openspindle_ports::Availability;
use openspindle_ports::LibraryReason;

use crate::state::AppState;

/// Whether models can be added now: not while others are.
pub(super) fn add_model(state: &AppState) -> Availability {
    match state.model_library.busy.as_deref() {
        Some("") => Availability::pending(LibraryReason::ChoosingModels),
        Some(file) => Availability::pending(LibraryReason::AddingModel { file: file.to_owned() }),
        None => Availability::allowed(),
    }
}
