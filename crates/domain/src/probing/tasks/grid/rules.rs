//! The advice for a grid operation, and what a setup's grids depend on in the machine

use openspindle_rules::{RuleFixes, RuleText};

use crate::diagnostics::{Place, QuickFix, operation_subject};
use crate::geometry::millimetres::EPSILON;
use crate::geometry::rect::{Box3, box_rect, contains, rect_at};
use crate::models::model::BoundingBox;
use crate::operations::operation::{OperationSource, ProbingSource};
use crate::primitives::Point3;
use crate::probing::placement::{PlacementContext, ProbeStart, placement_context};
use crate::probing::strategies::method_specs;
use crate::probing::strategy::TaskSpecs;
use crate::rules::diagnostics::edit_operation;
use crate::rules::stages::{DiagnosticDetails, OperationRuleSubject, OperationStage, RunStage, StageRule};
use crate::setup::setup::Setup;
use openspindle_nc::numbers::format_millimetres;
use openspindle_nc::numbers::{fixed, parse_number};

use super::params::GridParams;
use super::plan::{check_grid_params, grid_start};

/// The setup a grid operation belongs to. A setup gives it.
#[derive(Debug, Clone)]
pub struct GridSetupContext<'a> {
    pub placement: PlacementContext<'a>,
    /// The stock's box on the table.
    pub stock: Option<BoundingBox>,
}

/// A box on the bed, as an area place has it.
#[derive(Debug, Clone, Copy)]
struct Area {
    min: Point3,
    max: Point3,
}

impl Area {
    fn place(self) -> Place {
        Place::Area { min: self.min, max: self.max }
    }
}

/// Where an anchored grid is on the bed, at the stock top it probes; None from the probe
/// position, which the setup does not know.
fn grid_area(
    params: &GridParams,
    plate: &GridSetupContext<'_>,
    top: f64,
    start: Option<&ProbeStart>,
) -> Option<Area> {
    let Some(ProbeStart::Anchor(start)) = start else { return None };
    // Machine XY reaches the bed through the setup's anchors, as the viewer places it.
    let [x, y] = plate.placement.to_table(start.machine)?;
    Some(Area { min: [x, y, top], max: [x + params.size[0], y + params.size[1], top] })
}

/// A grid operation's grid as its advice reads it.
struct GridAdvice<'a> {
    params: GridParams,
    plate: GridSetupContext<'a>,
    /// None where the start does not resolve, which the compiler reports.
    start: Option<ProbeStart>,
}

/// A grid operation's grid as its advice reads it: its parameters, its setup, and where the grid
/// starts. None for another operation, a strategy the setup's machine does not support, or
/// parameters that do not parse within its ranges (the compiler reports those too).
fn grid_advice<'a>(subject: &OperationRuleSubject<'a>) -> Option<GridAdvice<'a>> {
    let OperationSource::Probing(source) = &subject.operation.source else { return None };
    let ProbingSource::Grid(grid) = source else { return None };
    let Some(TaskSpecs::Grid(specs)) =
        method_specs(source, subject.definition.probing.as_ref(), Some(subject.setup))
    else {
        return None;
    };
    let params = check_grid_params(&grid.params, &specs).ok()?;
    let plate = subject.setup;
    let context = GridSetupContext { placement: placement_context(plate), stock: plate.stock_box() };
    let start = grid_start(&params, &context.placement).ok();
    Some(GridAdvice { params, plate: context, start })
}

/// A grid against the setup's stock.
struct GridOnStock {
    params: GridParams,
    stock: BoundingBox,
    /// Where the grid is on the bed at the stock top; None from the probe position.
    grid: Option<Area>,
}

/// A grid against the setup's stock, with where the grid is on the bed at the stock top; None
/// without stock.
fn grid_on_stock(subject: &OperationRuleSubject<'_>) -> Option<GridOnStock> {
    let advice = grid_advice(subject)?;
    let stock = advice.plate.stock?;
    let grid = grid_area(&advice.params, &advice.plate, stock.max[2], advice.start.as_ref());
    Some(GridOnStock { params: advice.params, stock, grid })
}

fn exceeds_stock(params: &GridParams, stock: &BoundingBox) -> bool {
    let [width, depth] = params.size;
    let [stock_width, stock_depth, _] = stock.size();
    width > stock_width + EPSILON || depth > stock_depth + EPSILON
}

/// Where a failing grid is on the bed, when the setup knows.
fn grid_places(grid: Option<Area>) -> Option<Vec<Place>> {
    grid.map(|grid| vec![grid.place()])
}

/// A grid's checks against the stock: without stock, or larger than it, the later ones do not
/// apply.
const AUTO_LEVEL_STOCK_CHAIN: &str = "grid/stock";

fn details(subject: &OperationRuleSubject<'_>, places: Option<Vec<Place>>) -> DiagnosticDetails {
    DiagnosticDetails { about: Some(operation_subject(&subject.operation.id)), places, reason: None }
}

fn text(problem: impl Into<String>, details: DiagnosticDetails) -> RuleText<DiagnosticDetails> {
    RuleText { problem: problem.into(), advice: None, worst: None, details }
}

/// How an operation rule is reported: `StageRule::error` or `StageRule::warning`.
type Reported<'a> = fn(
    &'static str,
    &'static str,
    &'static str,
    fn(&OperationRuleSubject<'a>, f64) -> bool,
    openspindle_rules::Explain<OperationStage<'a>>,
) -> StageRule<OperationStage<'a>>;

fn operation_rule<'a>(
    id: &'static str,
    label: &'static str,
    description: &'static str,
    reported: Reported<'a>,
    chain: Option<&'static str>,
    test: fn(&OperationRuleSubject<'a>, f64) -> bool,
    explain: openspindle_rules::Explain<OperationStage<'a>>,
) -> StageRule<OperationStage<'a>> {
    let rule = reported(id, label, description, test, explain).fixes(edit_operation());
    match chain {
        Some(chain) => rule.chain(chain),
        None => rule,
    }
}

/// The advice for a grid operation: its anchors, and its grid against the stock.
pub fn grid_rules<'a>() -> Vec<StageRule<OperationStage<'a>>> {
    vec![
        operation_rule(
            "grid/factory-anchors",
            "Probe Grid Anchors Read",
            "A grid placed from the machine's factory default anchor positions lands wherever the machine's own anchors differ from them.",
            StageRule::warning,
            None,
            |subject, _| {
                !matches!(
                    grid_advice(subject).and_then(|advice| advice.start),
                    Some(ProbeStart::Anchor(start)) if start.factory
                )
            },
            |failure| {
                text(
                    "The anchor positions are factory defaults. Use Read anchors to verify them against the machine before Run.",
                    details(failure.first, None),
                )
            },
        ),
        operation_rule(
            "grid/stock-unspecified",
            "Probe Grid Stock Size",
            "A grid is checked against the stock, which needs its size.",
            StageRule::warning,
            Some(AUTO_LEVEL_STOCK_CHAIN),
            |subject, _| grid_advice(subject).is_none_or(|advice| advice.plate.stock.is_some()),
            |failure| {
                text(
                    "The stock size is unspecified, so the probe grid cannot be checked against it.",
                    details(failure.first, None),
                )
            },
        ),
        operation_rule(
            "grid/exceeds-stock",
            "Probe Grid Within the Stock Size",
            "A grid larger than the stock probes beside it, where there is nothing to measure.",
            StageRule::error,
            Some(AUTO_LEVEL_STOCK_CHAIN),
            |subject, _| grid_on_stock(subject).is_none_or(|fit| !exceeds_stock(&fit.params, &fit.stock)),
            |failure| {
                let fit = grid_on_stock(failure.first);
                let problem = match &fit {
                    Some(fit) => format!(
                        "The {} × {} mm probe grid is larger than the {} × {} mm stock.",
                        format_millimetres(fit.params.size[0]),
                        format_millimetres(fit.params.size[1]),
                        format_millimetres(fit.stock.size()[0]),
                        format_millimetres(fit.stock.size()[1])
                    ),
                    None => "The probe grid is larger than the stock.".to_owned(),
                };
                text(problem, details(failure.first, grid_places(fit.and_then(|fit| fit.grid))))
            },
        ),
        operation_rule(
            "grid/outside-stock",
            "Probe Grid on the Stock",
            "An anchored grid that extends beyond the stock as placed on the bed probes beside it.",
            StageRule::warning,
            Some(AUTO_LEVEL_STOCK_CHAIN),
            |subject, _| {
                let Some(fit) = grid_on_stock(subject) else { return true };
                let Some(grid) = fit.grid else { return true };
                let [stock_x, stock_y, _] = fit.stock.min;
                let [width, depth, _] = fit.stock.size();
                contains(
                    &rect_at([stock_x, stock_y], [width, depth]),
                    box_rect(&Box3 { min: grid.min, max: grid.max }),
                )
            },
            |failure| {
                text(
                    "The anchored probe grid extends beyond the stock as placed on the bed.",
                    details(
                        failure.first,
                        grid_places(grid_on_stock(failure.first).and_then(|fit| fit.grid)),
                    ),
                )
            },
        ),
    ]
}

/// Whether a setup probes a grid of its own, which clears the machine's earlier one first.
fn probes_grid(plate: &Setup) -> bool {
    plate
        .operations
        .iter()
        .any(|operation| matches!(operation.source, OperationSource::Probing(ProbingSource::Grid(_))))
}

/// What a setup's grids depend on in the machine: the height map it already applies.
pub fn grid_run_rules<'a>() -> Vec<StageRule<RunStage<'a>>> {
    vec![StageRule::<RunStage<'a>>::warning(
        "grid/earlier-map",
        "No Height Map from Earlier Probing",
        "The machine applies the height map it probed last until it is cleared, another replaces it or it restarts. A setup that probes none cuts along that map, with work Z set against it.",
        |subject, _| {
            subject.setup.is_none_or(|plate| {
                subject.operation.is_some() || subject.machine.compensation.is_none() || probes_grid(plate)
            })
        },
        |failure| {
            let compensation = failure.first.machine.compensation.unwrap_or(0.0);
            RuleText::problem(format!(
                "The machine still applies a height map from earlier probing ({} mm from lowest to highest), and this setup probes none, so its cuts follow that map. Keep it only for the same stock where it was probed; otherwise clear it and set work Z again.",
                format_millimetres(parse_number(&fixed(compensation, 3)))
            ))
        },
    )
    .fixes(RuleFixes { offer: |_| vec![QuickFix::ShowHeightMap], apply: None })]
}
