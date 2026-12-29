//! The Z1 firmware's 3D probing routines, M480.

use openspindle_reasons::ParamKey;
use std::sync::LazyLock;

use crate::diagnostics::Issue;
use crate::primitives::tool_number_text;
use crate::probing::parameters::{ParameterSpec, SpecAxis, SpecUnit};
use crate::probing::placement::{ProbeStart, held_start, placement_context};
use crate::probing::probe::ProbeProgram;
use crate::probing::strategy::{BoundProbe, ProbingMethod, StrategyId, any_issues};
use crate::probing::tasks::origin::params::{
    OriginParams, OriginSpecs, OriginStrategy, corner_inward, default_origin_params, finds_corner,
    origin_fields, sets_work_xy, sets_work_z,
};
use crate::probing::tasks::origin::plan::{origin_start_offset, plan_origin};
use crate::tools::tool::{ProbeTouch, Tool};
use openspindle_nc::numbers::format_millimetres;
use openspindle_nc::numbers::number_text;

use super::super::probe_3d::blocks::{ORIGIN_ROUTINE, routine_subcode};
use super::super::probing_nc::{firmware_millimetres, spec};
use super::super::wired_probe::travel::anchor_travel;

/// How far in one axis the probe moves out; X's and Y's differ only in their axis.
fn distance(axis: SpecAxis, key: ParamKey) -> ParameterSpec {
    spec(key, Some(axis), Some(SpecUnit::Millimetres), [10.0, 2.0, 100.0, 1.0], None)
}

/// Application limits, not a clearance check. The firmware's own defaults are 20 mm distances and
/// a 2 mm depth.
static ROUTINE_PARAMETERS: LazyLock<OriginSpecs> = LazyLock::new(|| OriginSpecs {
    distance: [
        distance(SpecAxis::X, ParamKey::OriginDistanceX),
        distance(SpecAxis::Y, ParamKey::OriginDistanceY),
    ],
    depth: spec(
        ParamKey::OriginDepth,
        Some(SpecAxis::Z),
        Some(SpecUnit::Millimetres),
        [2.0, 0.5, 50.0, 0.5],
        None,
    ),
});

/// The balls the routines take, mm: application limits. Each side the probe touches is set half
/// the ball beyond the ball's centre.
const BALL_MIN: f64 = 0.5;
const BALL_MAX: f64 = 10.0;

/// Why a pocket's centring needs a start height here: the firmware's pocket routine (ATCHandler's
/// fill_InPocket_scripts) touches the walls at the height it starts and never moves Z, while the
/// probe reaches its start at the clearance (the travel to an anchor and a probe change both leave
/// it there). Without one it searches above the pocket, touches nothing and alarms.
const POCKET_START_HEIGHT: &str = "The routine touches the walls at the height it starts, and the probe arrives at the clearance: set the start's Z to a height inside the pocket, below its rim.";

/// Lengths as the firmware prints its own routines' values.
fn mm(value: f64) -> String {
    firmware_millimetres(value)
}

/// A probe's ball, its diameter, when the routines take it; otherwise why not, as a sentence
/// about the probe that `held` names.
fn ball_of(tool: &Tool, held: &str) -> Result<f64, String> {
    let Some(diameter) = tool.diameter else {
        return Err(format!(
            "{held} has no ball diameter: set it in the tool library, or assign another probe."
        ));
    };
    if diameter < BALL_MIN || diameter > BALL_MAX {
        return Err(format!(
            "{held} has a {} mm ball, but the machine finds corners and centers only with a {} to {} mm ball: correct it in the tool library, or assign another probe.",
            format_millimetres(diameter),
            number_text(BALL_MIN),
            number_text(BALL_MAX)
        ));
    }
    Ok(diameter)
}

/// What the routine touches with which probe, and what it sets.
fn introduction(params: &OriginParams, subcode: u64, probe: &BoundProbe) -> Vec<String> {
    let [in_x, in_y] = corner_inward(params.corner);
    let side_x = if in_x > 0.0 { "left" } else { "right" };
    let side_y = if in_y > 0.0 { "front" } else { "back" };
    let code = format!("M{}.{subcode}", number_text(ORIGIN_ROUTINE));
    let what = params.strategy.id().label().to_lowercase();
    let title = if finds_corner(params.strategy) {
        format!("{what}, {}", params.corner.label().to_lowercase())
    } else {
        format!("{what}, {}", params.axes.label().replacen(" only", "", 1))
    };
    let mut lines = vec![format!("; {} - 3D probing: {title}", probe.tool.name)];
    match params.strategy {
        OriginStrategy::OutsideCorner => lines.extend([
            format!("; The firmware's corner routine ({code}) touches the top, then the {side_x} and {side_y} sides,"),
            "; and sets work X0 Y0 at the corner and Z0 on the top.".to_owned(),
        ]),
        OriginStrategy::InsideCorner => lines.extend([
            format!("; The firmware's corner routine ({code}) touches the top outside the corner, then moves in and"),
            format!("; touches the {side_x} and {side_y} walls: work X0 Y0 at the corner, Z0 on the top."),
        ]),
        OriginStrategy::PocketCenter => lines.extend([
            format!("; The firmware's centring routine ({code}) touches the walls either side from where the"),
            "; probe is, inside the pocket, and sets work X0 Y0 midway between them.".to_owned(),
        ]),
        OriginStrategy::BossCenter => lines.extend([
            format!("; The firmware's centring routine ({code}) touches the boss's top, then its sides either"),
            "; side, and sets work X0 Y0 midway between them and Z0 on the top.".to_owned(),
        ]),
    }
    lines.push(
        "; REQUIRE: homed machine, installed 3D probe with its cable in, tested probe signal.".to_owned(),
    );
    lines
}

/// Where to put the probe before Run, when the program does not travel there itself.
fn positioning(params: &OriginParams) -> Vec<String> {
    let [x, y] = origin_start_offset(params.strategy, params.corner, params.distance)
        .map(|value| format_millimetres(value.abs()));
    let place = match params.strategy {
        OriginStrategy::OutsideCorner => format!("about X{x} Y{y} in from the corner, over its top,"),
        OriginStrategy::InsideCorner => {
            format!("over the top outside the corner, about X{x} Y{y} beyond both walls")
        }
        OriginStrategy::PocketCenter => "over the pocket or bore, near its middle,".to_owned(),
        OriginStrategy::BossCenter => "over the middle of the boss".to_owned(),
    };
    vec![
        format!("; Position the probe {place} before Run;"),
        "; a probe change returns above it at the firmware's clearance height.".to_owned(),
    ]
}

/// The work axes the routine sets: "X, Y and Z".
fn set_axes(params: &OriginParams) -> String {
    let [x, y] = sets_work_xy(params.strategy, params.axes);
    let set: Vec<&str> = [(x, "X"), (y, "Y"), (sets_work_z(params.strategy), "Z")]
        .into_iter()
        .filter_map(|(sets, axis)| sets.then_some(axis))
        .collect();
    match set.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        Some((last, _)) => (*last).to_owned(),
        None => "undefined".to_owned(),
    }
}

/// What the program replaces, and what alarms.
fn precautions(params: &OriginParams) -> Vec<String> {
    let named = set_axes(params);
    vec![
        "; A search that touches nothing alarms the machine.".to_owned(),
        format!("; Replaces work {named} of the active coordinate system; the firmware saves G54."),
    ]
}

/// Why Override WCS stays on for the routines: they set the work offset themselves.
fn forced(params: &OriginParams) -> String {
    format!(
        "The machine's own probing cycle (M480) always sets work {} where it finds them: it cannot only measure.",
        set_axes(params)
    )
}

/// The firmware's routine (ATCHandler's M480): D the ball, X and Y the distances, Z the depth,
/// less what the routine does not read (`origin_fields`): a pocket's centring, touching no top,
/// does without the depth, and a centring routine skips an axis given as 0.
fn routine_block(params: &OriginParams, ball: f64, subcode: u64) -> String {
    let read = origin_fields(params.strategy, params.axes);
    let x = if read.distance[0] { params.distance[0] } else { 0.0 };
    let y = if read.distance[1] { params.distance[1] } else { 0.0 };
    let z = if read.depth { format!(" Z{}", mm(params.depth)) } else { String::new() };
    format!("M{}.{subcode} D{} X{} Y{}{z}", number_text(ORIGIN_ROUTINE), mm(ball), mm(x), mm(y))
}

/// The Z1 firmware's 3D probing routines (ATCHandler's M480), with a 3D touch probe in T9999, the
/// firmware's tool number for it, and its ball: corners and centres found from where the probe
/// starts, which set the work origin there and report each contact. One cycle performs the four
/// origin strategies, each its routine (`params.routine`, which the strategy sets).
pub const ROUTINES: ProbingMethod<OriginParams, OriginSpecs> = ProbingMethod {
    id: "makera-z1/m480",
    strategies: &[
        StrategyId::OutsideCorner,
        StrategyId::InsideCorner,
        StrategyId::PocketCenter,
        StrategyId::BossCenter,
    ],
    description: "The machine's own probing cycle finds the corner or center with the 3D probe, sets the work origin there and reports each contact.",
    runs_on: None,
    accepts: |profile, _machine| profile.touch == ProbeTouch::Xyz,
    refuses: Some(|tool, number| {
        ball_of(tool, &format!("{} in {}", tool.name, tool_number_text(number))).err()
    }),
    blocked: None,
    parameters: |_machine| ROUTINE_PARAMETERS.clone(),
    reads: Some(|params| origin_fields(params.strategy, params.axes)),
    defaults: |_plate, parameters, _machining, strategy| {
        default_origin_params(
            OriginStrategy::of(strategy).unwrap_or(OriginStrategy::OutsideCorner),
            parameters,
        )
    },
    generate: |input| {
        let plan = plan_origin(input.params, &placement_context(input.setup), &ROUTINE_PARAMETERS)
            .map_err(any_issues)?;
        // Where the machine already holds the probe where the user brought it, in the pocket,
        // the routine starts there.
        let held = held_start(&plan.params.placement);
        if plan.params.strategy == OriginStrategy::PocketCenter && plan.height.is_none() && !held {
            return Err(vec![Issue::error("pocket-start-height-missing".to_owned(), POCKET_START_HEIGHT)]);
        }
        let ball = ball_of(&input.probe.tool, &input.probe.tool.name)
            .map_err(|error| vec![Issue::error("ball-refused".to_owned(), error)])?;
        let params = &plan.params;
        let subcode = routine_subcode(params.strategy, params.corner);
        let mut lines = introduction(params, subcode, input.probe);
        if matches!(plan.start, ProbeStart::ProbePosition) && !held {
            lines.extend(positioning(params));
        }
        lines.extend(precautions(params));
        lines.extend((input.machine.nc.select)(input.probe));
        if let ProbeStart::Anchor(start) = &plan.start {
            lines.extend(anchor_travel(start));
        }
        if let Some(height) = plan.height {
            lines.push("; Down to the start's height.".to_owned());
            lines.push(format!("G0 Z{}", format_millimetres(height)));
        }
        // The firmware reads where the routine starts as it arrives, not after the moves queued
        // before it: wait for them, so it starts where they end.
        lines.push("; Wait for the moves before it: the routine starts from where they end.".to_owned());
        lines.push("M400".to_owned());
        lines.push(routine_block(params, ball, subcode));
        lines.push("M2".to_owned());
        Ok(ProbeProgram { nc: format!("{}\n", lines.join("\n")), review_line: None })
    },
    forces_work_offset: Some(forced),
};
