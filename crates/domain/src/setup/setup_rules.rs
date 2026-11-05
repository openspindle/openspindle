//! What a setup's import leaves for the user to check (the setup stage): each notice an import
//! or an update gave, until it is marked as reviewed; and what its composition could not place.

use openspindle_rules::{RuleFixes, RuleText};

use super::setup::Setup;
use crate::diagnostics::QuickFix;
use crate::rules::stages::{SetupStage, StageRule};

/// What the setup's assembly could not resolve (`Resolved::problems`), each as it words it.
fn unplaced(plate: &Setup) -> Vec<String> {
    plate.resolved().problems().iter().map(ToString::to_string).collect()
}

/// "Mark as reviewed": dismisses the notice.
fn review_fixes<'a>() -> RuleFixes<SetupStage<'a>> {
    RuleFixes {
        offer: |failure| {
            failure
                .first
                .notice
                .map(|notice| QuickFix::DismissNotice { notice_id: notice.id.clone() })
                .into_iter()
                .collect()
        },
        apply: None,
    }
}

pub fn setup_rules<'a>() -> Vec<StageRule<SetupStage<'a>>> {
    vec![
        StageRule::<SetupStage>::warning(
            "import/review-notice",
            "Import Reviewed",
            "What an import or an update set up from its program, to check against where the program came from before running it.",
            |subject, _| subject.notice.is_none(),
            |failure| {
                RuleText::problem(
                    failure.first.notice.map(|notice| notice.message.clone()).unwrap_or_default(),
                )
            },
        )
        .fixes(review_fixes()),
        StageRule::<SetupStage>::error(
            "setup/placement",
            "Setup Placed",
            "Everything in a setup is placed by where it sits on something else, and its joints are within their travel: what cannot be placed, or a joint beyond its limits, puts the models where they are not.",
            |subject, _| subject.notice.is_some() || unplaced(subject.setup).is_empty(),
            |failure| RuleText::problem(unplaced(failure.first.setup).join(" ")),
        ),
    ]
}
