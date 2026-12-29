//! The advice for an outline operation: its outline against the stock, and
//! its order.

use openspindle_rules::{RuleFixes, RuleText};

use crate::compile::toolpath_bounds::setup_machining;
use crate::diagnostics::{Place, QuickFix, operation_subject};
use crate::geometry::frame::translation;
use crate::geometry::rect::{Box3, box_rect, contains, map_rect, rect_at};
use crate::operations::kinds::operation_phase;
use crate::operations::operation::{Operation, OperationSource, Phase, ProbingSource};
use crate::rules::diagnostics::edit_operation;
use crate::rules::stages::{DiagnosticDetails, OperationRuleSubject, OperationStage, StageRule};

use super::super::origin::params::sets_work_xy;
use super::params::traces_edges;

/// The outline operation's source, when the subject's operation is one.
fn outline_source<'a>(
    subject: &OperationRuleSubject<'a>,
) -> Option<&'a crate::operations::operation::ProbingSourceOf<super::params::OutlineParams>> {
    match &subject.operation.source {
        OperationSource::Probing(ProbingSource::Outline(outline)) => Some(outline),
        _ => None,
    }
}

/// Where an outline operation's outline, the setup's cuts, leaves the stock as placed, at the
/// stock top where the trace follows it; None for another operation, without stock or cuts, or
/// with the outline on the stock.
fn outline_beyond_stock(subject: &OperationRuleSubject<'_>) -> Option<Place> {
    let outline = outline_source(subject)?;
    let stock = subject.setup.stock_box()?;
    if traces_edges(&outline.params) {
        return None;
    }
    let bounds = setup_machining(subject.setup, subject.definition).toolpath().ok()?;
    let origin = subject.setup.work_origin().ok()?;
    let on_table =
        map_rect(&box_rect(&Box3 { min: bounds.min, max: bounds.max }), translation([origin[0], origin[1]]));
    let [width, depth, _] = stock.size();
    let stock_rect = rect_at([stock.min[0], stock.min[1]], [width, depth]);
    if contains(&stock_rect, on_table) {
        return None;
    }
    let top = stock.max[2];
    Some(Place::Area {
        min: [on_table.min[0], on_table.min[1], top],
        max: [on_table.max[0], on_table.max[1], top],
    })
}

/// The 3D probing after an outline operation, and before the setup's machining, that sets work
/// X or Y: the trace runs where the machine's work X and Y were left, and the cuts go where the
/// probing sets them. None for another operation, or without such probing.
fn origin_after_outline<'a>(subject: &OperationRuleSubject<'a>) -> Option<&'a Operation> {
    let outline = outline_source(subject)?;
    // Edges are traced in machine coordinates, wherever work X and Y are.
    if traces_edges(&outline.params) {
        return None;
    }
    let operations = &subject.setup.operations;
    let index = operations.iter().position(|item| item.id == subject.operation.id)?;
    operations.iter().skip(index + 1).take_while(|item| operation_phase(item) == Phase::Setup).find(|item| {
        match &item.source {
            OperationSource::Probing(ProbingSource::Origin(origin)) => {
                sets_work_xy(origin.params.strategy, origin.params.axes).iter().any(|sets| *sets)
            }
            _ => false,
        }
    })
}

fn text(
    subject: &OperationRuleSubject<'_>,
    problem: String,
    places: Option<Vec<Place>>,
) -> RuleText<DiagnosticDetails> {
    RuleText {
        problem,
        advice: None,
        worst: None,
        details: DiagnosticDetails {
            about: Some(operation_subject(&subject.operation.id)),
            places,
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
    fixes: RuleFixes<OperationStage<'a>>,
) -> StageRule<OperationStage<'a>> {
    StageRule::warning(id, label, description, test, explain).fixes(fixes)
}

/// The advice for an outline operation: its outline against the stock, and its order.
pub fn outline_rules<'a>() -> Vec<StageRule<OperationStage<'a>>> {
    vec![
        warning(
            "outline/outside-stock",
            "Outline on the Stock",
            "Cuts that reach beyond the stock as placed are worth checking, which is what an outline trace is for.",
            |subject, _| outline_beyond_stock(subject).is_none(),
            |failure| {
                text(
                    failure.first,
                    "The cuts reach beyond the stock as placed; the trace follows where they go.".to_owned(),
                    outline_beyond_stock(failure.first).map(|outline| vec![outline]),
                )
            },
            edit_operation(),
        ),
        warning(
            "outline/after-machining",
            "Outline Before Machining",
            "A trace after machining has started checks the outline too late.",
            |subject, _| {
                if outline_source(subject).is_none() {
                    return true;
                }
                let operations = &subject.setup.operations;
                let index = operations.iter().position(|item| item.id == subject.operation.id).unwrap_or(0);
                operations.iter().take(index).all(|item| operation_phase(item) == Phase::Setup)
            },
            |failure| {
                text(
                    failure.first,
                    format!(
                        "{} runs after machining operations. Move it before them to check the outline first.",
                        failure.first.operation.name
                    ),
                    None,
                )
            },
            edit_operation(),
        ),
        warning(
            "outline/before-origin",
            "Outline at the Work Origin",
            "A trace before 3D probing that sets work X or Y follows where the machine's work origin was left, not where the cuts go.",
            |subject, _| origin_after_outline(subject).is_none(),
            |failure| {
                let origin = origin_after_outline(failure.first)
                    .map_or_else(|| "3D probing".to_owned(), |origin| origin.name.clone());
                text(
                    failure.first,
                    format!(
                        "{} runs before {origin} sets work X and Y, so it traces where the machine's work origin was left, not where the cuts go. Move it after {origin}.",
                        failure.first.operation.name
                    ),
                    None,
                )
            },
            RuleFixes {
                offer: |failure| {
                    vec![QuickFix::EditOperation { operation_id: failure.first.operation.id.clone() }]
                },
                apply: None,
            },
        ),
    ]
}
