//! The reply shapes of what a client reads that holds a reason: the app's own types, each reason
//! in them replaced by the words the user's views show (`Words`), so an agent reads what the user
//! does.

use openspindle_app::{Answer, Notice, Outcome, TaskRecord, TaskStatus};
use openspindle_ports::{SetupOutline, Words};
use serde_json::{Value, json};

/// What came of a command; a refusal by its reason's words.
pub(crate) fn outcome(outcome: &Outcome, words: Words) -> Value {
    match outcome {
        Outcome::Refused { reason } => json!({ "kind": "refused", "reason": words(reason) }),
        other => json!(other),
    }
}

/// A notice, its message and description in words.
pub(crate) fn notice(notice: &Notice, words: Words) -> Value {
    let mut value = json!(notice);
    value["message"] = json!(words(&notice.message));
    value["description"] = json!(notice.description.as_ref().map(words));
    value
}

/// A background task, why it failed or may have run in words.
pub(crate) fn task(record: &TaskRecord, words: Words) -> Value {
    let mut value = json!(record);
    if let TaskStatus::Failed(reason) | TaskStatus::Unverified(reason) = &record.status {
        value["status"]["reason"] = json!(words(reason));
    }
    value
}

/// How a request for approval ended, why it expired, or what came of approving it, in words.
pub(crate) fn answer(answer: &Answer, words: Words) -> Value {
    match answer {
        Answer::Approved(done) => json!({ "kind": "approved", "value": outcome(done, words) }),
        Answer::Expired(reason) => json!({ "kind": "expired", "value": words(reason) }),
        Answer::Denied => json!(answer),
    }
}

/// The project's setups, a PCB operation's generation error in words.
pub(crate) fn setups(plates: &[SetupOutline], words: Words) -> Value {
    let plate = |plate: &SetupOutline| {
        let mut value = json!(plate);
        for (index, operation) in plate.operations.iter().enumerate() {
            let error = operation.pcb.as_ref().and_then(|pcb| pcb.generation_error.as_ref());
            if let Some(error) = error {
                value["operations"][index]["pcb"]["generation_error"] = json!(words(error));
            }
        }
        value
    };
    Value::Array(plates.iter().map(plate).collect())
}
