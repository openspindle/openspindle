//! What the job needs of the work origin before Run (coordinate-model.md, "Resolving before a
//! run"): each operation's work origin resolves (`resolve_for_run`), else Run is blocked.

use openspindle_rules::RuleText;

use super::references::{Resolution, work_origin};
use crate::diagnostics::WORK_ORIGIN_SUBJECT;
use crate::rules::stages::{DiagnosticDetails, ReferenceRuleSubject, ReferenceStage, StageRule};

/// The work origin of the subject's operation, where it is in the job.
fn origin_at(subject: &ReferenceRuleSubject<'_>) -> Resolution {
    let index = subject.setup.operations.iter().position(|operation| operation.id == subject.operation.id);
    work_origin(subject.setup, index)
}

/// Whether the subject is the job's first operation, which a missing work origin is reported on
/// (it is missing for every operation alike).
fn is_first(subject: &ReferenceRuleSubject<'_>) -> bool {
    subject.setup.operations.first().is_some_and(|operation| operation.id == subject.operation.id)
}

fn about_origin(problem: String) -> RuleText<DiagnosticDetails> {
    RuleText {
        problem,
        advice: None,
        worst: None,
        details: DiagnosticDetails { about: Some(WORK_ORIGIN_SUBJECT), places: None, reason: None },
    }
}

/// The work origin resolves for every operation.
pub fn reference_rules<'a>() -> Vec<StageRule<ReferenceStage<'a>>> {
    vec![StageRule::<ReferenceStage>::error(
        "reference/work-origin-missing",
        "Work Origin Resolves",
        "The work origin is placed on a point of another model: when that is gone, the job has no zero and does not run until it is placed again.",
        |subject, _| !is_first(subject) || !origin_at(subject).is_missing(),
        |failure| {
            let origin = origin_at(failure.first);
            about_origin(format!("The work origin cannot be resolved: {}", origin.reason()))
        },
    )]
}
