//! The advice for a 3D probing operation: its anchors, its start's height, and
//! its order.

use std::cmp::Ordering;

use openspindle_rules::RuleText;

use crate::diagnostics::{Place, operation_subject};
use crate::geometry::millimetres::EPSILON;
use crate::operations::operation::{OperationSource, ProbingSource};
use crate::primitives::Point3;
use crate::probing::placement::{
    LaterGrid, ProbeStart, later_grids, placement_context, placement_height, touches_grid_starts,
};
use crate::probing::strategies::method_specs;
use crate::probing::strategy::TaskSpecs;
use crate::rules::diagnostics::edit_operation;
use crate::rules::stages::{DiagnosticDetails, OperationRuleSubject, OperationStage, StageRule};
use crate::setup::composition::work_origin;
use crate::setup::machine::machine_to_table;
use crate::setup::solids::{Solid, stands_under, wall_solids};
use openspindle_nc::numbers::format_millimetres;

use crate::probing::datum::{CORNER_FEATURE, datum_label, datum_on_table, on_stock, placed_datum_issue};

use super::params::{OriginStrategy, sets_work_z};
use super::plan::plan_origin;

/// A 3D probing operation's start as its advice reads it; None for another operation, a
/// strategy the setup's machine does not support, or parameters or an anchored start that do not
/// resolve (the compiler reports those).
fn probing_start(subject: &OperationRuleSubject<'_>) -> Option<ProbeStart> {
    let OperationSource::Probing(source) = &subject.operation.source else { return None };
    let ProbingSource::Origin(origin) = source else { return None };
    let Some(TaskSpecs::Origin(specs)) =
        method_specs(source, subject.definition.probing.as_ref(), Some(subject.setup))
    else {
        return None;
    };
    plan_origin(&origin.params, &placement_context(subject.setup), &specs).ok().map(|plan| plan.start)
}

/// An anchored start below the top of what stands there.
struct StartBelowTop {
    at: Point3,
    solid: Solid,
}

/// Where an anchored start with a height is on the bed, and the tallest of the stock and the
/// fixtures standing there (`fixture_solids`) whose top is above that height, which the probe
/// comes down into; None without one, for a start without a height or from the probe position,
/// and for a pocket's centring, which starts in the pocket it centres, below the top around it.
fn start_below_top(subject: &OperationRuleSubject<'_>) -> Option<StartBelowTop> {
    let OperationSource::Probing(ProbingSource::Origin(origin)) = &subject.operation.source else {
        return None;
    };
    let height = placement_height(&origin.params.placement)?;
    if origin.params.strategy == OriginStrategy::PocketCenter {
        return None;
    }
    let start = probing_start(subject);
    let plate = subject.setup;
    let Some(ProbeStart::Anchor(start)) = start else { return None };
    // Machine XY reaches the table through the setup's anchors, as the viewer places it.
    let [x, y] = machine_to_table(&plate.assembly, &plate.source())(start.machine);
    let stock = plate.stock_box();
    let mut solids: Vec<Solid> = stock
        .into_iter()
        .map(|bounds| Solid { name: "the stock".to_owned(), min: bounds.min, max: bounds.max })
        .collect();
    solids.extend(wall_solids(plate));
    solids.retain(|item| stands_under(item, &[x, y]) && item.max[2] > height + EPSILON);
    solids.sort_by(|a, b| b.max[2].partial_cmp(&a.max[2]).unwrap_or(Ordering::Equal));
    let solid = solids.into_iter().next()?;
    Some(StartBelowTop { at: [x, y, height], solid })
}

/// The stock feature an operation's datum names, where the setup's work origin is not:
/// its label and where it is, and how far off the work origin is in X, Y and Z. None for an
/// operation without a datum of its own on the stock (the default one is where projects
/// before it put the work origin, wherever that was), or one at the work origin.
fn datum_off_origin(subject: &OperationRuleSubject<'_>) -> Option<(String, Point3, Point3)> {
    let OperationSource::Probing(ProbingSource::Origin(origin)) = &subject.operation.source else {
        return None;
    };
    let datum = origin.params.datum.as_ref()?;
    if origin.params.strategy != OriginStrategy::OutsideCorner
        || !on_stock(datum, subject.setup.assembly.stock.as_ref())
    {
        return None;
    }
    let (resolved, table) = (subject.setup.resolved(), subject.setup.table().ok()?);
    let at = datum_on_table(&resolved, &table, datum)?.at;
    let origin = work_origin(&resolved, &table).ok()?;
    let off = [0, 1, 2].map(|axis| at[axis] - origin[axis]);
    if off.iter().all(|value| value.abs() <= EPSILON) {
        return None;
    }
    Some((datum_label(&resolved, Some(&table), datum, None), at, off))
}

/// The feature an operation's own datum names, where its routine does not find it on the
/// setup (`placed_datum_issue`): its label and why. None for an operation without a
/// datum of its own (the default, the stock's top corner, always is one) or one it finds.
fn datum_not_found(subject: &OperationRuleSubject<'_>) -> Option<(String, &'static str)> {
    let OperationSource::Probing(ProbingSource::Origin(origin)) = &subject.operation.source else {
        return None;
    };
    let datum = origin.params.datum.as_ref()?;
    let (resolved, table) = (subject.setup.resolved(), subject.setup.table().ok()?);
    let issue = placed_datum_issue(&resolved, &table, origin.params.strategy, datum)?;
    Some((datum_label(&resolved, Some(&table), datum, None), issue))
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
) -> StageRule<OperationStage<'a>> {
    StageRule::warning(id, label, description, test, explain).fixes(edit_operation())
}

/// The advice for a 3D probing operation: its anchors, its start's height, and its order.
pub fn origin_rules<'a>() -> Vec<StageRule<OperationStage<'a>>> {
    vec![
        // An outside corner touches the top, then the two sides beside its corner: anywhere but
        // at a corner of three planes or an upright outside edge, it touches something else.
        StageRule::error(
            "origin/datum-feature",
            "3D probing probes a corner",
            "An outside corner routine finds a top corner where three planes meet, or an upright outside edge: on any other vertex or edge of a body it touches something else.",
            |subject, _| datum_not_found(subject).is_none(),
            |failure| {
                let problem = match datum_not_found(failure.first) {
                    Some((label, issue)) => format!("This probing probes {label}. {issue}"),
                    None => CORNER_FEATURE.to_owned(),
                };
                text(failure.first, problem, None)
            },
        )
        .fixes(edit_operation()),
        // The routine sets work offset on the feature it probes; the program is cut from the work
        // origin. Apart, the cuts land as far off the stock.
        warning(
            "origin/datum-off-origin",
            "3D probing finds the work origin",
            "The work offset a 3D probing finds is the stock feature it probes: the setup's work origin should be there, or the program is cut that far off.",
            |subject, _| datum_off_origin(subject).is_none(),
            |failure| {
                let found = datum_off_origin(failure.first);
                let (problem, places) = match found {
                    Some((label, at, off)) => {
                        let axes: Vec<String> = ["X", "Y", "Z"]
                            .iter()
                            .zip(off)
                            .filter(|(_, value)| value.abs() > EPSILON)
                            .map(|(axis, value)| format!("{} mm in {axis}", format_millimetres(value.abs())))
                            .collect();
                        (
                            format!(
                                "This probing sets the work offset on {}, which is {} from the setup's work origin. Move the work origin there, or probe the feature the work origin is on.",
                                label.to_lowercase().replace("stock · ", "the stock's "),
                                axes.join(", ")
                            ),
                            Some(vec![Place::Point { at }]),
                        )
                    }
                    None => {
                        ("This probing sets the work offset away from the setup's work origin.".to_owned(), None)
                    }
                };
                text(failure.first, problem, places)
            },
        ),
        warning(
            "origin/factory-anchors",
            "3D probing anchors read",
            "A start placed from the machine's factory default anchor positions lands wherever the machine's own anchors differ from them.",
            |subject, _| {
                !matches!(
                    probing_start(subject),
                    Some(ProbeStart::Anchor(start)) if start.factory
                )
            },
            |failure| {
                text(
                    failure.first,
                    "The anchor positions are factory defaults. Use Read anchors to verify them against the machine before Run."
                        .to_owned(),
                    None,
                )
            },
        ),
        // The probe travels over its start at the clearance and comes down to the start's height,
        // then the routine searches down from there: below the top of what stands there, it comes
        // down into it.
        warning(
            "origin/start-below-top",
            "3D probing start above what is under it",
            "An anchored start's Z below the top of the stock or a fixture under it brings the probe down into it.",
            |subject, _| start_below_top(subject).is_none(),
            |failure| {
                let found = start_below_top(failure.first);
                let z = found.as_ref().map_or_else(String::new, |found| format_millimetres(found.at[2]));
                let place = match &found {
                    Some(found) => format!(
                        "{} {}, whose top is at Z {}",
                        if found.solid.min[2] < found.at[2] { "inside" } else { "through" },
                        found.solid.name,
                        format_millimetres(found.solid.max[2])
                    ),
                    None => "below the top of what is under it".to_owned(),
                };
                text(
                    failure.first,
                    format!(
                        "The probe comes down to Z {z} {place}: raise Z above it, or leave Z empty to search down from the clearance."
                    ),
                    found.map(|found| vec![Place::Point { at: found.at }]),
                )
            },
        ),
        // A routine that sets work Z does so as a touch-off does, from the position without height
        // compensation, while a later probe grid measures heights from its first point: work Z is
        // exact after the grid, and before it only where the grid starts. A grid from the probe
        // position does not start there even right after it, as the routine leaves the probe over
        // what it found rather than over the top it touched.
        warning(
            "origin/before-grid",
            "3D probing after the probe grid",
            "Work Z set by 3D probing before a probe grid is exact only where the grid starts.",
            |subject, _| {
                let OperationSource::Probing(source) = &subject.operation.source else { return true };
                let ProbingSource::Origin(origin) = source else { return true };
                if method_specs(source, subject.definition.probing.as_ref(), Some(subject.setup)).is_none() {
                    return true;
                }
                let moved: Vec<LaterGrid<'_>> = later_grids(subject.setup, subject.operation)
                    .into_iter()
                    .map(|grid| LaterGrid { adjacent: false, ..grid })
                    .collect();
                !sets_work_z(origin.params.strategy) || touches_grid_starts(&origin.params.placement, &moved)
            },
            |failure| {
                text(
                    failure.first,
                    "A later probe grid measures heights from its first point, so work Z is off by any height difference between that point and the top this probing touches. Move it after the probe grid, or probe where the grid starts.".to_owned(),
                    None,
                )
            },
        ),
    ]
}
