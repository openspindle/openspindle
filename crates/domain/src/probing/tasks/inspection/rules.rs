//! The advice for an inspection's settings: what it measures nothing useful with, such as fewer
//! than 3 points along an edge. These are rules, not compile errors: the NC is written all the
//! same, and the Design rules card shows them.

use openspindle_rules::RuleText;

use crate::diagnostics::operation_subject;
use crate::operations::operation::{OperationSource, ProbingSource};
use crate::probing::placement::{ProbePlacement, placement_height};
use crate::rules::diagnostics::edit_operation;
use crate::rules::stages::{DiagnosticDetails, OperationRuleSubject, OperationStage, StageRule};

use super::params::{InspectionParams, InspectionStrategy, RectangularFeatureKind, measured_edge};
use super::plan::inspected_edge;

/// An inspection's parameters; None for another operation.
fn inspection<'a>(subject: &OperationRuleSubject<'a>) -> Option<&'a InspectionParams> {
    match &subject.operation.source {
        OperationSource::Probing(ProbingSource::Inspection(source)) => Some(&source.params),
        _ => None,
    }
}

/// A straightness inspection's parameters; None for another operation.
fn straightness<'a>(subject: &OperationRuleSubject<'a>) -> Option<&'a InspectionParams> {
    inspection(subject).filter(|params| params.strategy == InspectionStrategy::Straightness)
}

/// A rectangle's parameters; None for another operation.
fn rectangle<'a>(subject: &OperationRuleSubject<'a>) -> Option<&'a InspectionParams> {
    inspection(subject).filter(|params| params.strategy == InspectionStrategy::RectangularFeature)
}

/// The length of a straightness inspection's edge where the setup has it.
fn edge_length(subject: &OperationRuleSubject<'_>, params: &InspectionParams) -> Option<f64> {
    let edge = inspected_edge(subject.setup, &measured_edge(params, subject.setup.assembly.stock.as_ref())?)?;
    Some((edge.end[0] - edge.start[0]).hypot(edge.end[1] - edge.start[1]))
}

fn text(subject: &OperationRuleSubject<'_>, problem: &str) -> RuleText<DiagnosticDetails> {
    RuleText {
        problem: problem.to_owned(),
        advice: None,
        worst: None,
        details: DiagnosticDetails {
            about: Some(operation_subject(&subject.operation.id)),
            places: None,
            reason: None,
        },
    }
}

fn warning<'a>(
    id: &'static str,
    label: &'static str,
    description: &'static str,
    test: fn(&OperationRuleSubject<'a>, f64) -> bool,
    explain: openspindle_rules::Explain<OperationStage<'a>>,
) -> StageRule<OperationStage<'a>> {
    StageRule::warning(id, label, description, test, explain).fixes(edit_operation())
}

/// The advice for an inspection's settings.
pub fn inspection_rules<'a>() -> Vec<StageRule<OperationStage<'a>>> {
    vec![
        warning(
            "inspection/line-points",
            "Straightness Points",
            "A line through fewer than 3 points has no straightness to measure.",
            |subject, _| straightness(subject).is_none_or(|params| params.points >= 3),
            |failure| {
                text(
                    failure.first,
                    "This straightness inspection touches fewer than 3 points, so it measures no straightness: touch 3 or more.",
                )
            },
        ),
        warning(
            "inspection/line-span",
            "Straightness Span",
            "Points spread over no length along the edge all touch the same place.",
            |subject, _| straightness(subject).is_none_or(|params| params.points < 2 || params.span > 0.0),
            |failure| {
                text(
                    failure.first,
                    "The points spread over no length, so they all touch the same place: give the span a length.",
                )
            },
        ),
        warning(
            "inspection/line-edge",
            "Straightness Edge on the Setup",
            "A straightness inspection measures an edge of the stock or of a fixture on its setup.",
            |subject, _| straightness(subject).is_none_or(|params| edge_length(subject, params).is_some()),
            |failure| {
                text(
                    failure.first,
                    "The edge this straightness inspection measures is not on the setup: choose another edge.",
                )
            },
        ),
        warning(
            "inspection/line-beyond-edge",
            "Straightness Span Within the Edge",
            "Points spread beyond an edge's ends touch past it.",
            |subject, _| {
                straightness(subject).is_none_or(|params| {
                    edge_length(subject, params).is_none_or(|length| params.span <= length)
                })
            },
            |failure| {
                text(
                    failure.first,
                    "The points spread further than the edge is long, so the outer ones touch past its ends: shorten the span.",
                )
            },
        ),
        warning(
            "inspection/rectangular-feature-size",
            "Rectangle Size",
            "A rectangle's touches start beyond its nominal sides, which need a size.",
            |subject, _| rectangle(subject).is_none_or(|params| params.size.iter().all(|size| *size > 0.0)),
            |failure| text(failure.first, "The rectangle has no size in X or Y: enter its nominal size."),
        ),
        warning(
            "inspection/pocket-overtravel",
            "Pocket Overtravel",
            "A pocket's touches start the overtravel inside its walls, so it must be less than half the pocket.",
            |subject, _| {
                rectangle(subject).is_none_or(|params| {
                    params.feature != RectangularFeatureKind::Pocket
                        || params.size.iter().all(|size| 2.0 * params.overtravel < *size)
                })
            },
            |failure| {
                text(
                    failure.first,
                    "The overtravel is half the pocket or more, so its touches start past its middle: lower the overtravel.",
                )
            },
        ),
        warning(
            "inspection/pocket-height",
            "Pocket Start Height",
            "A pocket's walls are touched at the height it starts, below its rim.",
            |subject, _| {
                rectangle(subject).is_none_or(|params| {
                    params.feature != RectangularFeatureKind::Pocket
                        || !matches!(params.placement, ProbePlacement::Anchor(_))
                        || placement_height(&params.placement).is_some()
                })
            },
            |failure| {
                text(
                    failure.first,
                    "The probe arrives over the pocket at its travel height and touches its walls there: set the start's Z to a height inside the pocket.",
                )
            },
        ),
    ]
}
