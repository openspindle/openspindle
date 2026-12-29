//! Problem flags (P19): a flag in the 3D view at each place a setup's diagnostics are about: every placed diagnostic of every setup but the design rules' violations,
//! which the results card lists. A flag is a pole up from its point with a pennant at its top,
//! in the error's or the warning's colour, and a pick of its own: a click opens the results card.

use glam::Vec3;
use openspindle_ports::{DiagnosticLevel, RunCheckGroup, ToolpathData};
use openspindle_scene::{LineStyle, PickId, Segment};

use super::OverlayInput;
use super::convert::point;
use super::picks::ScenePick;

/// How tall a flag's pole is, and the pennant's height and length (turned a quarter between X
/// and Y so that it shows from the front and from the side), millimetres.
const POLE: f32 = 12.0;
const PENNANT_HEIGHT: f32 = 6.0;
const PENNANT_LENGTH: f32 = 8.0;

/// The places a setup's program flags, with their levels, in the order its flags are numbered.
pub(crate) fn placed(data: &ToolpathData) -> impl Iterator<Item = (DiagnosticLevel, [f64; 3])> {
    data.diagnostics
        .iter()
        .filter(|d| d.check != RunCheckGroup::DesignRules)
        .flat_map(|d| d.places.iter().map(|place| (d.level, place.point)))
}

/// Adds the problem flags.
pub(super) fn push(input: &OverlayInput<'_>, out: &mut Vec<Segment>) {
    for (plate, placed_at) in input.outline.setups.iter().zip(input.layout) {
        let Some(data) = input.sources.toolpath(&plate.id) else { continue };
        let work = placed_at.work();
        for (flag, (level, [x, y, z])) in placed(data).enumerate() {
            let style = match level {
                DiagnosticLevel::Error => LineStyle::Error,
                DiagnosticLevel::Warning => LineStyle::Warning,
            };
            let pick = input.picks.id(&ScenePick::Flag { setup: plate.id.clone(), index: flag });
            flag_at(work.transform_point3(point(x, y, z)), style, pick, out);
        }
    }
}

/// A pole from `at` up to a pennant (a triangle's outline) pointing along X and Y.
fn flag_at(at: Vec3, style: LineStyle, pick: Option<PickId>, out: &mut Vec<Segment>) {
    let mut line = |start: Vec3, end: Vec3| out.push(Segment { start, end, style, pick });
    let top = at + Vec3::Z * POLE;
    let base = top - Vec3::Z * PENNANT_HEIGHT;
    let tip = top - Vec3::Z * (PENNANT_HEIGHT / 2.0) + Vec3::new(1.0, 1.0, 0.0).normalize() * PENNANT_LENGTH;
    line(at, top);
    line(top, tip);
    line(tip, base);
}
