//! OpenSpindle's own outline trace with the probe's pointer.

use crate::compile::cutting_bounds::round_outward;
use crate::diagnostics::Issue;
use crate::geometry::rect::{Box3, box_rect};
use crate::primitives::Point3;
use crate::probing::parameters::defaults_of;
use crate::probing::placement::{
    AnchorPlacement, PlacementFailure, ProbePlacement, ProbeStart, placement_context, resolve_placement,
};
use crate::probing::probe::ProbeProgram;
use crate::probing::strategy::{
    BoundProbe, Generation, MachineProbing, ProbingMethod, StrategyId, StrategyInput, any_issues,
};
use crate::probing::tasks::inspection::params::{STOCK_SIDES, stock_edge};
use crate::probing::tasks::outline::params::{OutlineParams, OutlineSpecs, OutlineTarget};
use crate::probing::tasks::outline::plan::{OutlineInputs, PlannedTrace, plan_outline};
use crate::setup::item_edges::{ItemEdge, item_edges};
use crate::setup::setup::Setup;
use openspindle_nc::numbers::{format_millimetres, round_millimetres};
use openspindle_nc::writer::{MILLIMETRES, NcLine, written};

use super::specs::{GenericMethodId, has_specs, specs_of};

const INTRODUCTION: [&str; 3] = [
    "Outline trace",
    "Traces the edges of the setup's work area with the probe's pointer.",
    "REQUIRE: homed machine, installed probe; work X/Y set to the setup's work origin.",
];
const EDGES_INTRODUCTION: [&str; 4] = [
    "Outline trace",
    "Traces chosen edges of the setup's stock and fixtures with the probe's pointer, in machine",
    "coordinates from the setup's first anchor, where its setup puts them.",
    "REQUIRE: homed machine, installed probe; the setup's anchors read from its machine.",
];

/// A pause to check the outline.
fn pause() -> [NcLine; 2] {
    [
        NcLine::comment("Check the outline against the stock and fixtures, then Resume or Stop."),
        NcLine::pause(),
    ]
}

/// Comments, one a line.
fn comments(texts: &[&str]) -> Vec<NcLine> {
    texts.iter().map(|text| NcLine::comment(*text)).collect()
}

/// A probe's pointer the machine cannot switch on traces nothing. Such a machine does not run
/// the trace (`runs_on`), so this only guards its NC.
fn no_pointer() -> Issue {
    Issue::error("no-pointer".to_owned(), "This machine cannot switch on a probe's pointer to trace with.")
}

fn placement_failure(failure: PlacementFailure) -> &'static str {
    match failure {
        PlacementFailure::AnchorSnapshotMissing => {
            "Edges are traced from the anchors of the setup's machine: read them."
        }
        PlacementFailure::AnchorUnavailable => "The setup's anchors have no first anchor.",
        PlacementFailure::OutOfRange => "An edge lies beyond the supported coordinate range.",
    }
}

fn edge_error(failure: PlacementFailure) -> Issue {
    Issue::error("edge-placement".to_owned(), placement_failure(failure))
}

fn owned(lines: &[&str]) -> impl Iterator<Item = String> {
    lines.iter().map(|line| (*line).to_owned())
}

/// Machine X and Y of a bed point: the setup's first anchor plus its X and Y on the bed.
fn on_machine(plate: &Setup, point: &Point3) -> Result<[f64; 2], Issue> {
    let context = placement_context(plate);
    let first = context.anchors.first().cloned();
    let start = resolve_placement(
        &ProbePlacement::Anchor(AnchorPlacement {
            anchor_id: first.as_ref().map_or_else(String::new, |anchor| anchor.id.clone()),
            offset: [round_millimetres(point[0]), round_millimetres(point[1])],
            height: None,
        }),
        &context,
        None,
    );
    match (first, start) {
        (_, Err(failure)) => Err(edge_error(failure)),
        (Some(_), Ok(ProbeStart::Anchor(start))) => {
            let [mx, my] = start.machine;
            Ok([round_millimetres(mx), round_millimetres(my)])
        }
        _ => Err(edge_error(PlacementFailure::AnchorUnavailable)),
    }
}

/// Whether two points are the same in X and Y.
fn same(a: &Point3, b: &Point3) -> bool {
    (a[0] - b[0]).abs() < 1e-6 && (a[1] - b[1]).abs() < 1e-6
}

/// The trace of chosen edges, in machine coordinates: the pointer on, up to its machine Z, then
/// each edge from its start, an edge reversed where that continues the one before without a
/// travel, at the trace feed, and a pause to check them if the operation asks for one.
fn trace_edges(
    params: &OutlineParams,
    edges: &[ItemEdge],
    plate: &Setup,
    probe: &BoundProbe,
    machine: &MachineProbing,
) -> Generation {
    let Some(pointer) = machine.nc.pointer else { return Err(vec![no_pointer()]) };
    let mut moves: Vec<NcLine> = vec![];
    let mut at: Option<Point3> = None;
    for edge in edges {
        let reversed = at.is_some_and(|at| !same(&edge.start, &at) && same(&edge.end, &at));
        let (from, to) = if reversed { (edge.end, edge.start) } else { (edge.start, edge.end) };
        let start = on_machine(plate, &from).map_err(|issue| vec![issue])?;
        let end = on_machine(plate, &to).map_err(|issue| vec![issue])?;
        if at.is_none_or(|at| !same(&from, &at)) {
            moves.push(NcLine::machine_rapid().axis('X', start[0]).axis('Y', start[1]));
        }
        moves.push(NcLine::machine_linear().axis('X', end[0]).axis('Y', end[1]).feed(params.feed));
        at = Some(to);
    }
    let labels: Vec<&str> = edges.iter().map(|edge| edge.label.as_str()).collect();
    let mut introduction = comments(&EDGES_INTRODUCTION);
    introduction.push(NcLine::comment(format!("Edges: {}.", labels.join(", "))));
    let mut lines = written(&introduction, &MILLIMETRES);
    lines.extend((machine.nc.select)(probe));
    lines.extend(owned(pointer.on));
    let mut trace = vec![NcLine::machine_rapid().axis('Z', params.travel_z)];
    trace.extend(moves);
    if params.pause_after_scan {
        trace.extend(pause());
    }
    trace.push(NcLine::end());
    lines.extend(written(&trace, &MILLIMETRES));
    Ok(ProbeProgram { nc: format!("{}\n", lines.join("\n")), review_line: None })
}

/// A new outline's parameters: the method's defaults and a pause to check it; a setup without
/// cuts has its stock's outline to trace.
fn defaults(
    plate: &Setup,
    parameters: &OutlineSpecs,
    machining: &crate::compile::toolpath_bounds::SetupMachining<'_>,
    _: StrategyId,
) -> OutlineParams {
    let values = defaults_of(parameters);
    let stock =
        plate.assembly.stock.as_ref().filter(|_| plate.stock().is_some() && machining.toolpath().is_err());
    OutlineParams {
        travel_z: values.travel_z,
        feed: values.feed,
        pause_after_scan: true,
        target: stock.map(|stock| OutlineTarget::Edges {
            edges: STOCK_SIDES.iter().map(|side| stock_edge(stock, *side)).collect(),
        }),
    }
}

/// The outline is the setup's other operations' toolpath bounds, or its items' edges where its
/// setup puts them, so it never goes stale.
fn generate(input: &StrategyInput<'_, OutlineParams>) -> Generation {
    let StrategyInput { params, setup: plate, probe, machine, machining } = *input;
    let Some(pointer) = machine.nc.pointer else { return Err(vec![no_pointer()]) };
    let toolpath = || machining.toolpath();
    let edges = || item_edges(plate);
    let plan = plan_outline(
        params,
        OutlineInputs { toolpath: &toolpath, edges: &edges },
        &specs_of::<OutlineSpecs>(machine),
    )
    .map_err(any_issues)?;
    let bounds = match &plan.trace {
        PlannedTrace::Edges { edges } => return trace_edges(&plan.params, edges, plate, probe, machine),
        PlannedTrace::Toolpath { bounds } => round_outward(bounds),
    };
    let rect = box_rect(&Box3 { min: bounds.min, max: bounds.max });
    let [x0, y0, x1, y1] = [rect.min[0], rect.min[1], rect.max[0], rect.max[1]];
    let OutlineParams { travel_z, feed, pause_after_scan, .. } = plan.params;
    let mm = format_millimetres;
    let mut introduction = comments(&INTRODUCTION);
    introduction.push(NcLine::comment(format!(
        "Outline: X{} to X{}, Y{} to Y{} in work coordinates.",
        mm(x0),
        mm(x1),
        mm(y0),
        mm(y1)
    )));
    let mut lines = written(&introduction, &MILLIMETRES);
    lines.extend((machine.nc.select)(probe));
    lines.extend(owned(pointer.on));
    let mut trace = vec![
        NcLine::machine_rapid().axis('Z', travel_z),
        NcLine::rapid().axis('X', x0).axis('Y', y0),
        NcLine::linear().axis('X', x0).axis('Y', y1).feed(feed),
        NcLine::linear().axis('X', x1).axis('Y', y1),
        NcLine::linear().axis('X', x1).axis('Y', y0),
        NcLine::linear().axis('X', x0).axis('Y', y0),
    ];
    if pause_after_scan {
        trace.extend(pause());
    }
    trace.push(NcLine::end());
    lines.extend(written(&trace, &MILLIMETRES));
    Ok(ProbeProgram { nc: format!("{}\n", lines.join("\n")), review_line: None })
}

/// OpenSpindle's own trace of the setup's toolpath bounds, rounded outwards, with the probe's
/// pointer: the pointer on, up to a machine Z clear of the stock, then the rectangle in work
/// coordinates from its lower-left corner at the trace feed, and a pause to check it if the
/// operation asks for one. Nothing touches, so the job reviews no measurement.
pub const GENERIC_TRACE: ProbingMethod<OutlineParams, OutlineSpecs> = ProbingMethod {
    id: "outline",
    strategies: &[StrategyId::OutlineTrace],
    description: "Traces the setup's work area, or chosen edges of its stock and fixtures, with the probe's pointer.",
    runs_on: Some(|machine| machine.nc.pointer.is_some() && has_specs(machine, GenericMethodId::Outline)),
    accepts: |probe, _| probe.pointer,
    refuses: None,
    blocked: None,
    parameters: |machine| specs_of::<OutlineSpecs>(machine),
    reads: None,
    defaults,
    generate,
    // Nothing touches: no work offset.
    forces_work_offset: None,
};
