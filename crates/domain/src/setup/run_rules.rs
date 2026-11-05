//! What Run needs of the setup itself.

use openspindle_rules::RuleText;

use crate::diagnostics::SETUP_SUBJECT;
use crate::rules::stages::{DiagnosticDetails, RunStage, StageRule};

/// The setup's gates before Run: without a setup, it has no operations to check.
pub const SETUP_CHAIN: &str = "setup";

/// A failure's text about the setup.
fn about_setup(problem: &str) -> RuleText<DiagnosticDetails> {
    RuleText {
        problem: problem.to_owned(),
        advice: None,
        worst: None,
        details: DiagnosticDetails { about: Some(SETUP_SUBJECT), places: None, reason: None },
    }
}

/// What Run needs of the setup itself: a setup, with operations.
pub fn setup_run_rules<'a>() -> Vec<StageRule<RunStage<'a>>> {
    vec![
        StageRule::<RunStage>::error(
            "run/setup",
            "Setup",
            "Run machines a setup, so there must be one.",
            |subject, _| subject.setup.is_some(),
            |_| about_setup("Add a setup in Prepare."),
        )
        .chain(SETUP_CHAIN),
        StageRule::<RunStage>::error(
            "run/operations",
            "Operations",
            "A setup without operations it machines (none, or only suppressed ones) has nothing to run; Prepare reports nothing for it.",
            // Run's subjects are the setup as it machines (`active_setup`).
            |subject, _| subject.setup.is_none_or(|plate| !plate.operations.is_empty()),
            |_| about_setup("Add an operation to this setup, or stop suppressing one."),
        )
        .chain(SETUP_CHAIN),
    ]
}
