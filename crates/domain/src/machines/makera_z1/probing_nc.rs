//! The Z1's probing NC that generic methods are made of, and their ranges on it.

use openspindle_reasons::ParamKey;
use std::sync::LazyLock;

use crate::primitives::to_micrometre;
use crate::probing::generic::specs::GenericSpecs;
use crate::probing::parameters::{ParameterSpec, SpecAxis, SpecUnit};
use crate::probing::strategy::{BoundProbe, ProbeIndicator, ProbePointer, ProbingNc, TouchMotion};
use crate::probing::tasks::inspection::params::InspectionSpecs;
use crate::probing::tasks::outline::params::OutlineSpecs;
use crate::probing::tasks::single_surface::params::SingleSurfaceSpecs;
use openspindle_nc::numbers::number_text;

use super::wired_probe::travel::{CLEARANCE_Z, MACHINE_Z, PROBE_TRAVEL_LIMIT, anchor_travel};

/// A parameter of the Z1's methods: its label, axis and unit, its default, range and step
/// (`[default, min, max, step]`), and what the Z1 does with it beyond what it is.
pub(crate) fn spec(
    key: ParamKey,
    axis: Option<SpecAxis>,
    unit: Option<SpecUnit>,
    [default, min, max, step]: [f64; 4],
    note: Option<String>,
) -> ParameterSpec {
    ParameterSpec { key, note, default, min, max, step, unit, axis, integer: None }
}

/// The generic touch-off's ranges on the Z1: application limits, not a clearance check. The
/// default travel is the one the firmware's own Z probe uses on the Z1 (`coordinate.toolrack_z`):
/// a probe change ends at the firmware's clearance Z near the top of travel, as anchored travel
/// does, and the search has to reach the stock from there.
pub static TOUCH_PARAMETERS: LazyLock<SingleSurfaceSpecs> = LazyLock::new(|| SingleSurfaceSpecs {
    probe_travel: spec(
        ParamKey::SingleSurfaceProbeTravel,
        Some(SpecAxis::Z),
        Some(SpecUnit::Millimetres),
        [108.0, 1.0, 150.0, 1.0],
        None,
    ),
    clearance: spec(
        ParamKey::SingleSurfaceClearance,
        Some(SpecAxis::Z),
        Some(SpecUnit::Millimetres),
        [5.0, 0.5, 50.0, 0.5],
        None,
    ),
});

/// A length as the firmware prints its own probing's values (ATCHandler's scripts): three
/// decimals at most.
pub fn firmware_millimetres(value: f64) -> String {
    number_text(to_micrometre(value))
}

/// The supplied Z1 configuration's probe speeds (mm/min) and back-off (mm) between the fast and
/// the slow touch: `atc.probe.fast_rate_mm_m`, `slow_rate_mm_m` and `retract_mm`, as the
/// firmware's own Z probe uses them. Its configuration sets no feed for coming down to a side
/// touch's depth: an inspection's own feed does.
pub const SINGLE_SURFACE_MOTION: TouchMotion =
    TouchMotion { fast_feed: 500.0, slow_feed: 100.0, back_off: 1.0, approach_feed: None };

/// The defaults are those of the firmware's own margin scan on the Z1: its configured clearance Z
/// (`coordinate.clearance_z`) and trace speed (`atc.margin_rate_mm_m`). The trace stays within
/// the Z the machine moves in; the feeds are application limits. Neither is a clearance check.
pub static TRACE_PARAMETERS: LazyLock<OutlineSpecs> = LazyLock::new(|| OutlineSpecs {
    travel_z: spec(
        ParamKey::OutlineTravelZ,
        Some(SpecAxis::Z),
        Some(SpecUnit::Millimetres),
        [CLEARANCE_Z, MACHINE_Z.min, MACHINE_Z.max, 1.0],
        Some(format!("Makera configures the Z1's clearance at {}.", number_text(CLEARANCE_Z))),
    ),
    feed: spec(
        ParamKey::OutlineFeed,
        None,
        Some(SpecUnit::MillimetresPerMinute),
        [1000.0, 100.0, 3000.0, 100.0],
        None,
    ),
});

/// M5 stops the spindle, G21 G90 selects millimetres and absolute distances, and M6 changes to
/// the probe by hand: the firmware calibrates it on the tool setter and returns over where the
/// change began (`fill_change_scripts`, `fill_cali_scripts`). A probe already held changes
/// nothing.
fn select(probe: &BoundProbe) -> Vec<String> {
    vec!["M5".to_owned(), "G21 G90".to_owned(), format!("M6 T{}", probe.number)]
}

/// The Z1's probing NC that generic methods are made of, as its firmware (1.1.2) runs it: the
/// probe change and the probe's laser are ATCHandler.cpp's, the touch speeds and the clearance
/// `src/configZ1.default`'s, as Makera sets them on the Z1 and Z1 Pro.
pub const Z1_PROBING_NC: ProbingNc = ProbingNc {
    select,
    // M494.0 switches the probe's laser on. It is not queued with the moves, so nothing switches
    // it off again: the firmware does that itself after five minutes or at the next tool change.
    pointer: Some(ProbePointer { on: &["M494.0"] }),
    // The probe's laser shows a touch-off: M494.1 switches it on until M494.2 switches it off.
    indicator: ProbeIndicator { touching: &["M494.1"], touched: &["M494.2"] },
    // Up to the clearance Makera configures, then over the start in machine coordinates.
    travel: anchor_travel,
    touch: SINGLE_SURFACE_MOTION,
    // A played file's G38.2 reports nothing on the Z1 (only its own routines print contacts), so
    // inspection runs on it only interactively, each touch sent on its own.
    reports_contacts: false,
};

/// A count of the Z1's inspection: whole numbers only.
fn count(key: ParamKey, range: [f64; 4]) -> ParameterSpec {
    ParameterSpec { integer: Some(true), ..spec(key, None, None, range, None) }
}

/// A length of the Z1's inspection along an axis, or none.
fn length(key: ParamKey, axis: Option<SpecAxis>, range: [f64; 4]) -> ParameterSpec {
    spec(key, axis, Some(SpecUnit::Millimetres), range, None)
}

/// How far above the top an inspection travels between touches, by default.
const INSPECTION_CLEARANCE: f64 = 3.0;

/// The inspection's ranges on the Z1: application limits, not a clearance check. Its probe travel
/// is at most what the machine's Z admits (`PROBE_TRAVEL_LIMIT`) below the clearance it travels at
/// above the top, which is also its default: a touch from the top, and the travel above it, then
/// fit the machine's Z together. The touches'
/// slow feed and back-off are the firmware's own (`SINGLE_SURFACE_MOTION`). Few points or a zero span
/// are allowed here and flagged by the task's rules.
pub static INSPECTION_PARAMETERS: LazyLock<InspectionSpecs> = LazyLock::new(|| InspectionSpecs {
    points: count(ParamKey::InspectionPoints, [3.0, 1.0, 50.0, 1.0]),
    span: length(ParamKey::InspectionSpan, None, [20.0, 0.0, 300.0, 1.0]),
    size: [
        length(ParamKey::InspectionSizeX, Some(SpecAxis::X), [30.0, 0.0, 300.0, 0.1]),
        length(ParamKey::InspectionSizeY, Some(SpecAxis::Y), [30.0, 0.0, 300.0, 0.1]),
    ],
    points_per_side: count(ParamKey::InspectionPointsPerSide, [1.0, 1.0, 2.0, 1.0]),
    depth: length(ParamKey::InspectionDepth, Some(SpecAxis::Z), [2.0, 0.5, 50.0, 0.5]),
    approach: length(ParamKey::InspectionApproach, None, [5.0, 1.0, 50.0, 0.5]),
    overtravel: length(ParamKey::InspectionOvertravel, None, [5.0, 1.0, 50.0, 0.5]),
    feed: spec(
        ParamKey::InspectionFeed,
        None,
        Some(SpecUnit::MillimetresPerMinute),
        [SINGLE_SURFACE_MOTION.fast_feed, 50.0, 1000.0, 10.0],
        None,
    ),
    probe_travel: length(
        ParamKey::InspectionProbeTravel,
        Some(SpecAxis::Z),
        [PROBE_TRAVEL_LIMIT - INSPECTION_CLEARANCE, 1.0, PROBE_TRAVEL_LIMIT - INSPECTION_CLEARANCE, 1.0],
    ),
    clearance: length(
        ParamKey::InspectionClearance,
        Some(SpecAxis::Z),
        [INSPECTION_CLEARANCE, 0.5, 50.0, 0.5],
    ),
    tolerance: length(ParamKey::InspectionTolerance, None, [0.05, 0.001, 10.0, 0.01]),
});

/// The Z1's ranges and defaults for the generic methods.
pub static Z1_GENERIC_SPECS: LazyLock<GenericSpecs> = LazyLock::new(|| GenericSpecs {
    touch: TOUCH_PARAMETERS.clone(),
    outline: TRACE_PARAMETERS.clone(),
    inspection: INSPECTION_PARAMETERS.clone(),
});
