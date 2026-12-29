//! Rectangular auto-leveling with the Z1 firmware's G32 R1.

use openspindle_reasons::ParamKey;
use std::sync::LazyLock;

use crate::probing::parameters::{ParameterSpec, SpecAxis, SpecUnit};
use crate::probing::placement::{AnchorStart, ProbeStart, placement_context};
use crate::probing::probe::ProbeProgram;
use crate::probing::strategy::{BoundProbe, ProbingMethod, StrategyId, any_issues};
use crate::probing::tasks::grid::fit::setup_grid_params;
use crate::probing::tasks::grid::params::{GridParams, GridSpecs};
use crate::probing::tasks::grid::plan::plan_grid;
use crate::tools::tool::ProbeTouch;
use openspindle_nc::numbers::format_millimetres;

use super::super::probing_nc::spec;
use super::super::wired_probe::travel::{CLEARANCE_Z, provenance, quoted};

/// A grid's count of probe points along an axis.
fn points(key: ParamKey) -> ParameterSpec {
    ParameterSpec { integer: Some(true), ..spec(key, None, None, [5.0, 2.0, 15.0, 1.0], None) }
}

/// The wired probe grid bounds. They are application limits, not a clearance check; the included
/// firmware configuration allows at most 15 × 15 points.
static GRID_PARAMETERS: LazyLock<GridSpecs> = LazyLock::new(|| GridSpecs {
    size: [
        spec(
            ParamKey::GridWidth,
            Some(SpecAxis::X),
            Some(SpecUnit::Millimetres),
            [50.0, 1.0, 200.0, 0.1],
            None,
        ),
        spec(
            ParamKey::GridDepth,
            Some(SpecAxis::Y),
            Some(SpecUnit::Millimetres),
            [50.0, 1.0, 200.0, 0.1],
            None,
        ),
    ],
    points: [points(ParamKey::GridColumns), points(ParamKey::GridRows)],
    clearance: spec(
        ParamKey::GridClearance,
        Some(SpecAxis::Z),
        Some(SpecUnit::Millimetres),
        [2.0, 0.5, 10.0, 0.1],
        Some(
            "Firmware H value after the first surface contact; not an absolute initial Z position."
                .to_owned(),
        ),
    ),
});

/// What the program is, by the probe it probes with.
fn title(probe: &BoundProbe) -> String {
    format!("; {} - rectangular auto-leveling", probe.tool.name)
}

const INTRODUCTION: [&str; 2] = [
    "; The firmware measures the grid and applies Z compensation.",
    "; REQUIRE: homed machine, installed/calibrated probe, tested probe signal.",
];
const POSITION_PROBE: &str =
    "; Position probe above the lower-left grid corner; confirm initial Z and travel.";
const PRECAUTIONS: [&str; 3] = [
    "; Check firmware probe speeds, maximum travel, offsets and initial_height.",
    "; Keep the entire grid and clearance moves within stock and clear of fixtures.",
    "; G32 measures real heights internally and enables compensation; no work-zero is set.",
];
/// M494.0 switches the probe's laser on; M495 switches it itself.
const LASER_ON: &str = "M494.0";
const GRID_FROM_PROBE: &str = "; Grid extends positive X and Y from the current probe position.";
const REVIEW_PAUSE: [&str; 2] =
    ["; Review pause: check the measured height map (M375.1), then Resume or Stop.", "M0"];
const CONCLUSION: [&str; 3] = [
    "; Verify successful probing in the controller before any subsequent machining.",
    "; Compensation remains active; M370 clears it when deliberately requested.",
    "M2",
];

/// Ordinary queued moves, never M496's deferred main-loop action: up to the clearance, then over
/// the grid's start.
fn anchor_travel(start: &AnchorStart) -> Vec<String> {
    vec![
        format!("; Probe placement: stored anchor {}; {}.", quoted(&start.anchor.id), provenance(start.factory)),
        "; Rises to the machine's clearance before moving in X and Y; verify homing and firmware initial_height."
            .to_owned(),
        "G21 G90".to_owned(),
        "; Clear previous height compensation before machine-coordinate travel.".to_owned(),
        "M370".to_owned(),
        format!("G53 G0 Z{}", format_millimetres(CLEARANCE_Z)),
        format!("G53 G0 X{} Y{}", format_millimetres(start.machine[0]), format_millimetres(start.machine[1])),
    ]
}

/// R1: the grid from where the probe is, the probe position or the G53 target (X0 Y0).
fn probe_block(params: &GridParams) -> String {
    let mm = format_millimetres;
    format!(
        "G32 R1 X0 Y0 A{} B{} I{} J{} H{}",
        mm(params.size[0]),
        mm(params.size[1]),
        params.points[0],
        params.points[1],
        mm(params.clearance)
    )
}

fn texts(lines: &[&str]) -> impl Iterator<Item = String> {
    lines.iter().map(|line| (*line).to_owned())
}

/// Rectangular auto-leveling with the Z1 firmware's G32 R1, with a Z touch probe in T0: the
/// firmware measures the grid and applies Z compensation. The job starts from the probe's
/// position, or travels to a stored anchor first.
pub const HEIGHT_MAP: ProbingMethod<GridParams, GridSpecs> = ProbingMethod {
    id: "makera-z1/height-map",
    strategies: &[StrategyId::HeightMap],
    description: "The machine probes the grid itself, reports the height map and compensates later cuts for it.",
    runs_on: None,
    accepts: |profile, _machine| profile.touch == ProbeTouch::Z,
    refuses: None,
    blocked: None,
    parameters: |_machine| GRID_PARAMETERS.clone(),
    reads: None,
    defaults: |plate, parameters, machining, _strategy| setup_grid_params(plate, parameters, machining),
    generate: |input| {
        let plan =
            plan_grid(input.params, &placement_context(input.setup), &GRID_PARAMETERS).map_err(any_issues)?;
        let select = (input.machine.nc.select)(input.probe);
        let mut lines: Vec<String> = vec![title(input.probe)];
        match &plan.start {
            ProbeStart::ProbePosition => {
                lines.extend(texts(&INTRODUCTION));
                lines.push(POSITION_PROBE.to_owned());
                lines.extend(texts(&PRECAUTIONS));
                lines.extend(select);
                lines.push(LASER_ON.to_owned());
                lines.push(GRID_FROM_PROBE.to_owned());
                lines.push(probe_block(&plan.params));
            }
            ProbeStart::Anchor(start) => {
                lines.extend(texts(&INTRODUCTION));
                lines.extend(texts(&PRECAUTIONS));
                lines.extend(select);
                lines.push(LASER_ON.to_owned());
                lines.extend(anchor_travel(start));
                lines.push(probe_block(&plan.params));
            }
        }
        let review = plan.params.review_after_probe;
        if review {
            lines.extend(texts(&REVIEW_PAUSE));
        }
        let review_line = review.then_some(lines.len());
        lines.extend(texts(&CONCLUSION));
        Ok(ProbeProgram { nc: format!("{}\n", lines.join("\n")), review_line })
    },
    // G32 sets no work offset.
    forces_work_offset: None,
};
