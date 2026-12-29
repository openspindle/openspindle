//! OpenSpindle's own inspection: G38.2 touches against an edge's or a rectangle's sides, each
//! fast, a back-off and slowly, in relative distances as the touch-off's in Z. It measures; it
//! never sets a work origin. A played file's contacts are its result, so it runs in a job only
//! on machines whose firmware reports them (`ProbingNc::reports_contacts`).

use crate::diagnostics::Issue;
use crate::probing::placement::{ProbeStart, placement_context};
use crate::probing::probe::ProbeProgram;
use crate::probing::strategy::{
    Generation, InspectionMethod, MachineProbing, ProbingMethod, StrategyId, StrategyInput, any_issues,
};
use crate::probing::tasks::inspection::fit::played_contacts;
use crate::probing::tasks::inspection::params::{
    InspectionParams, InspectionSpecs, inspection_fields, measured_edge,
};
use crate::probing::tasks::inspection::plan::{
    InspectionTouch, edge_along, plan_inspection, setup_inspection_params,
};
use openspindle_nc::writer::{MILLIMETRES, NcLine, written};

use super::specs::{GenericMethodId, has_specs, specs_of};

const INTRODUCTION: [&str; 3] = [
    "Inspection",
    "Touches the sides it measures with G38.2; each contact is the result. Sets no work origin.",
    "REQUIRE: homed machine, installed/calibrated 3D probe; the setup's anchors read from its machine.",
];

/// Why a machine cannot inspect in a job: its firmware reports nothing of a played file's
/// touches, so the job would measure nothing it could show.
pub const NO_PLAYED_CONTACTS: &str = "This machine reports no contacts from a played file, so inspection runs only interactively, not in a job.";

/// Why an inspection in a job needs a stored anchor: its touches are placed in machine X and Y
/// from where it starts.
const ANCHORED_START: &str =
    "In a job, an inspection starts at a stored anchor: set Relative to an anchor of the setup's machine.";

fn blocked(
    _: &crate::setup::setup::Setup,
    machine: &MachineProbing,
    _: Option<&InspectionParams>,
) -> Option<String> {
    (!machine.nc.reports_contacts).then(|| NO_PLAYED_CONTACTS.to_owned())
}

/// A relative move in X and Y, with the axes that move.
fn along_xy(line: NcLine, x: f64, y: f64) -> NcLine {
    let line = if x.abs() > 1e-9 { line.axis('X', x) } else { line };
    if y.abs() > 1e-9 { line.axis('Y', y) } else { line }
}

/// A touch against a side, from the travel Z, its start in machine X and Y at `machine`: over
/// its start, down to it at its approach feed, fast, back off, slowly, back to its start and up
/// again.
fn side_touch(touch: &InspectionTouch, machine: [f64; 2], travel_z: f64) -> Vec<NcLine> {
    let [dx, dy, _] = touch.direction;
    let over =
        NcLine::machine_rapid().axis('X', machine[0] + touch.start[0]).axis('Y', machine[1] + touch.start[1]);
    let down = touch.start[2] - travel_z;
    let mut lines = vec![NcLine::absolute(), over.clone(), NcLine::relative()];
    if down.abs() > 1e-9 {
        lines.push(NcLine::linear().axis('Z', down).feed(touch.approach_feed));
    }
    let back = touch.back_off + 1.0;
    lines.extend([
        along_xy(NcLine::probe(), dx * touch.distance, dy * touch.distance).feed(touch.fast_feed),
        along_xy(NcLine::rapid(), -dx * touch.back_off, -dy * touch.back_off),
        along_xy(NcLine::probe(), dx * back, dy * back).feed(touch.slow_feed),
        NcLine::absolute(),
        over,
        NcLine::relative(),
    ]);
    if down.abs() > 1e-9 {
        lines.push(NcLine::rapid().axis('Z', -down));
    }
    lines
}

/// The touch on the top, straight down from where the probe is, then up to the travel Z.
fn top_touch(touch: &InspectionTouch, travel_z: f64) -> Vec<NcLine> {
    vec![
        NcLine::relative(),
        NcLine::probe().axis('Z', -touch.distance).feed(touch.fast_feed),
        NcLine::rapid().axis('Z', touch.back_off),
        NcLine::probe().axis('Z', -(touch.back_off + 1.0)).feed(touch.slow_feed),
        NcLine::rapid().axis('Z', travel_z),
    ]
}

fn generate(input: &StrategyInput<'_, InspectionParams>) -> Generation {
    let StrategyInput { params, setup: plate, probe, machine, .. } = *input;
    if !machine.nc.reports_contacts {
        return Err(vec![Issue::error("no-played-contacts".to_owned(), NO_PLAYED_CONTACTS)]);
    }
    let along =
        measured_edge(params, plate.assembly.stock.as_ref()).and_then(|edge| edge_along(plate, &edge));
    let specs = specs_of::<InspectionSpecs>(machine);
    let plan = plan_inspection(params, &placement_context(plate), &specs, along, &machine.nc.touch)
        .map_err(any_issues)?;
    let ProbeStart::Anchor(start) = &plan.start else {
        return Err(vec![Issue::error("inspection-anchored-start".to_owned(), ANCHORED_START)]);
    };
    let nc = &machine.nc;
    let introduction: Vec<NcLine> = INTRODUCTION.iter().map(|text| NcLine::comment(*text)).collect();
    let mut lines = written(&introduction, &MILLIMETRES);
    lines.extend((nc.select)(probe));
    lines.extend((nc.travel)(start));
    let mut touches = vec![];
    if let Some(height) = plan.height {
        touches.extend([NcLine::absolute(), NcLine::rapid().axis('Z', height)]);
    }
    let run = &plan.run;
    if let Some(top) = &run.top {
        touches.extend(top_touch(top, run.travel_z));
    }
    for touch in &run.sides {
        touches.extend(side_touch(touch, start.machine, run.travel_z));
    }
    touches.extend([NcLine::absolute(), NcLine::end()]);
    lines.extend(written(&touches, &MILLIMETRES));
    Ok(ProbeProgram { nc: format!("{}\n", lines.join("\n")), review_line: None })
}

/// OpenSpindle's own inspection of an edge's straightness or a rectangle: from an anchored start
/// over the top (a pocket's at its height), a touch down on the top, then each side touch from
/// the travel Z in machine X and Y, fast, a back-off and slowly. It sets no work origin. It
/// runs in a job only where the machine reports a played file's contacts (`blocked`); its
/// contacts read as `played_contacts`.
pub const GENERIC_INSPECTION: InspectionMethod = InspectionMethod {
    method: ProbingMethod {
        id: "inspection",
        strategies: &[StrategyId::Straightness, StrategyId::RectangularFeature],
        description: "Touches an edge at points along it, or a boss's or pocket's sides, with the 3D probe and measures them from the contacts.",
        runs_on: Some(|machine| has_specs(machine, GenericMethodId::Inspection)),
        accepts: |profile, _| profile.touch == crate::tools::tool::ProbeTouch::Xyz,
        refuses: None,
        blocked: Some(blocked),
        parameters: |machine| specs_of::<InspectionSpecs>(machine),
        reads: Some(inspection_fields),
        defaults: setup_inspection_params,
        generate,
        // It measures; it never sets a work offset.
        forces_work_offset: None,
    },
    contacts: played_contacts,
};
