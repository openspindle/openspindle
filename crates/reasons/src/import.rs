//! Why an import of NC programs or a project refuses a step now.

use serde::{Deserialize, Serialize};

/// Why an import of NC programs or a project refuses a step now.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "import", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum ImportReason {
    OneAtATime {
        kind: String,
    },
    /// "No import is waiting for an answer."
    NoneWaitingAnswer,
    /// "The import does not ask that."
    DoesNotAsk,
    /// "That is not one of the question's choices."
    NotAChoice,
    /// "No import is waiting."
    NoneWaiting,
}
