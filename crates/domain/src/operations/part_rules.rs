//! What suppressing parts of an operation's toolpath leaves to check.

use openspindle_rules::RuleText;

use super::toolpath_parts::{SuppressedParts, suppressed_parts};
use crate::diagnostics::operation_subject;
use crate::primitives::plural;
use crate::rules::diagnostics::edit_operation;
use crate::rules::stages::{DiagnosticDetails, OperationRuleSubject, OperationStage, StageRule};

/// The parts an operation suppresses; None for one that suppresses none.
fn suppressing(subject: &OperationRuleSubject<'_>) -> Option<SuppressedParts> {
    let operation = subject.operation;
    operation.suppressed_parts.as_ref().filter(|points| !points.is_empty())?;
    suppressed_parts(operation, &subject.definition.tool_numbers)
}

/// A failure's text about the operation.
fn about_operation(subject: &OperationRuleSubject<'_>, problem: String) -> RuleText<DiagnosticDetails> {
    RuleText {
        problem,
        advice: None,
        worst: None,
        details: DiagnosticDetails {
            about: Some(operation_subject(&subject.operation.id)),
            places: None,
            reason: None,
        },
    }
}

/// What suppressing parts of an operation's toolpath leaves to check.
pub fn part_rules<'a>() -> Vec<StageRule<OperationStage<'a>>> {
    vec![
        StageRule::<OperationStage>::warning(
            "parts/unmatched",
            "Suppressed Paths Found",
            "A path is suppressed by where it is, so it stays suppressed when its toolpath is generated again; one that no path lies at any more suppresses nothing.",
            |subject, _| suppressing(subject).is_none_or(|parts| parts.unmatched.is_empty()),
            |failure| {
                let first = failure.first;
                let missing = suppressing(first).map_or(0, |parts| parts.unmatched.len());
                about_operation(
                    first,
                    format!(
                        "{} of {} no longer {} a path of its toolpath, which cuts elsewhere now. Check which paths it suppresses.",
                        plural(missing, "suppressed path"),
                        first.operation.name,
                        if missing == 1 { "matches" } else { "match" }
                    ),
                )
            },
        )
        .fixes(edit_operation()),
        StageRule::<OperationStage>::warning(
            "parts/all-suppressed",
            "Paths Left to Cut",
            "An operation whose paths are all suppressed still changes tools and starts the spindle, to cut nothing.",
            |subject, _| {
                suppressing(subject).is_none_or(|parts| parts.matched.len() < parts.parts.len())
            },
            |failure| {
                let first = failure.first;
                about_operation(
                    first,
                    format!(
                        "Every path of {} is suppressed, so it changes tools and starts the spindle to cut nothing. Suppress the operation instead.",
                        first.operation.name
                    ),
                )
            },
        )
        .fixes(edit_operation()),
    ]
}
