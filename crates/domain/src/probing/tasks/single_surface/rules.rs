//! The advice for a single surface operation: its anchors, its point against the
//! stock, its order.

use openspindle_rules::RuleText;

use crate::diagnostics::{Place, operation_subject};
use crate::geometry::rect::{contains, rect_at};
use crate::operations::operation::{OperationSource, ProbingSource};
use crate::primitives::Point3;
use crate::probing::placement::{ProbeStart, later_grids, placement_context, touches_grid_starts};
use crate::probing::strategies::method_specs;
use crate::probing::strategy::TaskSpecs;
use crate::rules::diagnostics::edit_operation;
use crate::rules::stages::{DiagnosticDetails, OperationRuleSubject, OperationStage, StageRule};
use crate::setup::machine::machine_to_table;

use super::plan::{SingleSurfaceIssueCode, plan_single_surface};

/// A touch-off operation as its advice reads it: where it starts, None where the anchored point
/// does not resolve (the compiler reports why). None for another operation, a strategy the
/// setup's machine does not support, or parameters that do not parse within its ranges (the
/// compiler reports those too).
fn single_surface_advice(subject: &OperationRuleSubject<'_>) -> Option<Option<ProbeStart>> {
    let OperationSource::Probing(source) = &subject.operation.source else { return None };
    let ProbingSource::SingleSurface(touch) = source else { return None };
    let Some(TaskSpecs::SingleSurface(specs)) =
        method_specs(source, subject.definition.probing.as_ref(), Some(subject.setup))
    else {
        return None;
    };
    match plan_single_surface(&touch.params, &placement_context(subject.setup), &specs) {
        Ok(plan) => Some(Some(plan.start)),
        Err(issues) => (!issues.iter().any(|issue| issue.code == SingleSurfaceIssueCode::InvalidParameters))
            .then_some(None),
    }
}

/// An anchored touch point on the bed, and whether it is over the stock as placed.
struct TouchOnStock {
    at: Point3,
    on_stock: bool,
}

/// Where an anchored touch point is on the bed, and whether it is over the stock as placed;
/// None without stock, from the probe position, or without the setup's anchors.
fn touch_on_stock(subject: &OperationRuleSubject<'_>) -> Option<TouchOnStock> {
    let start = single_surface_advice(subject).flatten();
    let (Some(stock), Some(ProbeStart::Anchor(start))) = (subject.setup.stock_box(), start) else {
        return None;
    };
    // Machine XY reaches the table through the setup's anchors, as the viewer places it.
    let [x, y] = machine_to_table(&subject.setup.assembly, &subject.setup.source())(start.machine);
    let [stock_x, stock_y, stock_z] = stock.min;
    let [width, depth, _] = stock.size();
    Some(TouchOnStock {
        // Beside the stock, at the height of what it stands on.
        at: [x, y, stock_z],
        on_stock: contains(&rect_at([stock_x, stock_y], [width, depth]), [x, y]),
    })
}

/// The stock checks of a touch point: without stock, it cannot be placed on it.
const AUTO_Z_HEIGHT_STOCK_CHAIN: &str = "single-surface/stock";

fn text(
    subject: &OperationRuleSubject<'_>,
    problem: &str,
    places: Option<Vec<Place>>,
) -> RuleText<DiagnosticDetails> {
    RuleText {
        problem: problem.to_owned(),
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
    chain: Option<&'static str>,
    test: fn(&OperationRuleSubject<'a>, f64) -> bool,
    explain: openspindle_rules::Explain<OperationStage<'a>>,
) -> StageRule<OperationStage<'a>> {
    let rule = StageRule::warning(id, label, description, test, explain).fixes(edit_operation());
    match chain {
        Some(chain) => rule.chain(chain),
        None => rule,
    }
}

/// The advice for a single surface operation: its anchors, its point against the stock, its order.
pub fn single_surface_rules<'a>() -> Vec<StageRule<OperationStage<'a>>> {
    vec![
        warning(
            "single-surface/factory-anchors",
            "Single Surface Anchors Read",
            "A touch point placed from the machine's factory default anchor positions lands wherever the machine's own anchors differ from them.",
            None,
            |subject, _| {
                !matches!(
                    single_surface_advice(subject).flatten(),
                    Some(ProbeStart::Anchor(start)) if start.factory
                )
            },
            |failure| {
                text(
                    failure.first,
                    "The anchor positions are factory defaults. Use Read anchors to verify them against the machine before Run.",
                    None,
                )
            },
        ),
        warning(
            "single-surface/stock-unspecified",
            "Single Surface Stock Size",
            "A touch point is checked against the stock, which needs its size.",
            Some(AUTO_Z_HEIGHT_STOCK_CHAIN),
            |subject, _| single_surface_advice(subject).is_none() || subject.setup.stock().is_some(),
            |failure| {
                text(
                    failure.first,
                    "The stock size is unspecified, so the touch point cannot be checked against it.",
                    None,
                )
            },
        ),
        warning(
            "single-surface/outside-stock",
            "Single Surface Point on the Stock",
            "An anchored touch point off the stock sets work Z on another surface.",
            Some(AUTO_Z_HEIGHT_STOCK_CHAIN),
            |subject, _| touch_on_stock(subject).is_none_or(|touch| touch.on_stock),
            |failure| {
                text(
                    failure.first,
                    "The anchored probe point is off the stock as placed on the bed, so the probe would set work Z on another surface.",
                    touch_on_stock(failure.first).map(|touch| vec![Place::Point { at: touch.at }]),
                )
            },
        ),
        warning(
            "single-surface/before-grid",
            "Single Surface After the Probe Grid",
            "Work Z set before a probe grid is exact only where the grid starts.",
            None,
            |subject, _| {
                let OperationSource::Probing(source) = &subject.operation.source else { return true };
                let ProbingSource::SingleSurface(touch) = source else { return true };
                method_specs(source, subject.definition.probing.as_ref(), Some(subject.setup)).is_none()
                    || touches_grid_starts(
                        &touch.params.placement,
                        &later_grids(subject.setup, subject.operation),
                    )
            },
            |failure| {
                text(
                    failure.first,
                    "A later probe grid measures heights from its first point, so work Z is off by any height difference between that point and this one. Move it after the probe grid, or probe where the grid starts.",
                    None,
                )
            },
        ),
    ]
}
