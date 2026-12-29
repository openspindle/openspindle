//! OpenSpindle's own touch-off.

use crate::diagnostics::Issue;
use crate::probing::placement::{ProbeStart, placement_context};
use crate::probing::probe::ProbeProgram;
use crate::probing::strategy::{
    Generation, ProbingMethod, StrategyId, StrategyInput, TouchMotion, any_issues,
};
use crate::probing::tasks::single_surface::fit::setup_single_surface_params;
use crate::probing::tasks::single_surface::params::{
    SingleSurfaceParams, SingleSurfaceSpecs, SingleSurfaceValues,
};
use crate::probing::tasks::single_surface::plan::plan_single_surface;
use openspindle_nc::numbers::format_millimetres;
use openspindle_nc::writer::{MILLIMETRES, NcLine, written};

use super::specs::{GenericMethodId, has_specs, specs_of};

const INTRODUCTION: [&str; 3] = [
    "Z surface",
    "Touches the stock top and sets work Z0 there with G10 L20.",
    "REQUIRE: homed machine, installed/calibrated probe, tested probe signal.",
];
/// With Override WCS off: the touch is the result, and work Z stays.
const MEASURING: [&str; 3] = [
    "Z surface",
    "Touches the stock top and leaves work Z as it is (Override WCS off): the contact is the result.",
    "REQUIRE: homed machine, installed/calibrated probe, tested probe signal.",
];
const POSITION_PROBE: [&str; 2] = [
    "Position the probe above the point to touch before Run;",
    "it touches straight down from where the probe change leaves it.",
];

/// Comments, one a line.
fn comments(texts: &[&str]) -> Vec<NcLine> {
    texts.iter().map(|text| NcLine::comment(*text)).collect()
}

/// Why a touch-off that only measures cannot run in a job here: the machine would report nothing
/// of it.
const NO_PLAYED_CONTACTS: &str = "This machine reports no contacts from a played file, so with Override WCS off a Z surface in a job measures nothing: turn Override WCS on, or run it interactively.";

fn precautions(travel: &str, sets: bool) -> Vec<NcLine> {
    let mut lines = vec![NcLine::comment(format!(
        "The probe searches at most {travel} mm down; no contact alarms the machine."
    ))];
    if sets {
        lines.push(NcLine::comment("Replaces work Z of the active coordinate system."));
    }
    lines
}

/// The touch-off itself, straight down from where the probe is: a fast touch at most
/// `probe_travel` down, the machine's back-off, a slow touch at most 1 mm past where the fast one
/// stopped, then, with `sets`, work Z0 at the contact (G10 L20 P0 sets it in the active
/// coordinate system) and up to the clearance; without, up the clearance from the contact, work
/// Z as it was. Some firmwares read G38.2 distances as relative in any mode; G91 says so for
/// every reader.
fn single_surface(values: SingleSurfaceValues, touch: &TouchMotion, sets: bool) -> Vec<NcLine> {
    let mut lines = vec![
        NcLine::comment("Touch fast, back off, touch again slowly (relative G38.2 distances)."),
        NcLine::relative(),
        NcLine::probe().axis('Z', -values.probe_travel).feed(touch.fast_feed),
        NcLine::rapid().axis('Z', touch.back_off),
        NcLine::probe().axis('Z', -(touch.back_off + 1.0)).feed(touch.slow_feed),
    ];
    match sets {
        true => lines.extend([
            NcLine::absolute(),
            NcLine::comment("The probed surface is the stock top: work Z0."),
            NcLine::touch_off_z(0.0),
            NcLine::rapid().axis('Z', values.clearance),
        ]),
        false => lines.extend([
            NcLine::comment("Up the clearance from the contact; work Z stays."),
            NcLine::rapid().axis('Z', values.clearance),
            NcLine::absolute(),
        ]),
    }
    lines
}

fn generate(input: &StrategyInput<'_, SingleSurfaceParams>) -> Generation {
    let StrategyInput { params, setup: plate, probe, machine, .. } = *input;
    let plan =
        plan_single_surface(params, &placement_context(plate), &specs_of::<SingleSurfaceSpecs>(machine))
            .map_err(any_issues)?;
    let sets = plan.params.override_wcs;
    if !sets && !machine.nc.reports_contacts {
        return Err(vec![Issue::error("no-played-contacts".to_owned(), NO_PLAYED_CONTACTS)]);
    }
    let nc = &machine.nc;
    let introduction = if sets { &INTRODUCTION } else { &MEASURING };
    let mut lines = comments(introduction);
    if matches!(plan.start, ProbeStart::ProbePosition) {
        lines.extend(comments(&POSITION_PROBE));
    }
    lines.extend(precautions(&format_millimetres(plan.params.probe_travel), sets));
    let mut lines = written(&lines, &MILLIMETRES);
    lines.extend((nc.select)(probe));
    lines.extend(nc.indicator.touching.iter().map(|line| (*line).to_owned()));
    if let ProbeStart::Anchor(start) = &plan.start {
        lines.extend((nc.travel)(start));
    }
    lines.extend(written(&single_surface(plan.params.values(), &nc.touch, sets), &MILLIMETRES));
    lines.extend(nc.indicator.touched.iter().map(|line| (*line).to_owned()));
    lines.push(NcLine::end().write(&MILLIMETRES));
    Ok(ProbeProgram { nc: format!("{}\n", lines.join("\n")), review_line: None })
}

/// OpenSpindle's own touch-off: from the probe position, or from an anchored start the machine
/// travels to, a fast G38.2 touch down, a back-off and a slow touch, then work Z0 at the contact
/// (G10 L20) and up to the clearance. With Override WCS off it leaves work Z as it is, on a
/// machine that reports a played file's contacts (its result). It touches with G38.2 wherever it
/// starts.
pub const GENERIC_TOUCH: ProbingMethod<SingleSurfaceParams, SingleSurfaceSpecs> = ProbingMethod {
    id: "touch",
    strategies: &[StrategyId::SingleSurface],
    description: "Touches down with the probe from where it is or from a stored anchor, fast then slowly, and sets work Z at the contact.",
    runs_on: Some(|machine| has_specs(machine, GenericMethodId::Touch)),
    // Any touch probe touches down along Z; a pointer is not used.
    accepts: |_, _| true,
    refuses: None,
    blocked: None,
    parameters: |machine| specs_of::<SingleSurfaceSpecs>(machine),
    reads: None,
    defaults: |plate, parameters, machining, _| setup_single_surface_params(plate, parameters, machining),
    generate,
    forces_work_offset: None,
};
