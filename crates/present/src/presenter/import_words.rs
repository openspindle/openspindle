//! Why an import of NC programs or a project refuses a step now, as views say it.

use openspindle_ports::ImportReason;

/// A import reason as a sentence.
pub(crate) fn import_text(reason: &ImportReason) -> String {
    match reason {
        ImportReason::OneAtATime { kind } => {
            format!("Open one {kind} at a time, separately from NC programs.")
        }
        ImportReason::NoneWaitingAnswer => "No import is waiting for an answer.".to_owned(),
        ImportReason::DoesNotAsk => "The import does not ask that.".to_owned(),
        ImportReason::NotAChoice => "That is not one of the question's choices.".to_owned(),
        ImportReason::NoneWaiting => "No import is waiting.".to_owned(),
    }
}
