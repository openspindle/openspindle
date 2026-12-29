//! A new touch-off fitted to its setup.

use crate::compile::toolpath_bounds::SetupMachining;
use crate::geometry::frame::XY;
use crate::geometry::rect::{Rect, rect_center};
use crate::models::composition::Point;
use crate::probing::parameters::defaults_of;
use crate::probing::placement::{AnchorPlacement, ProbePlacement, anchor_placement_at, placement_anchors};
use crate::setup::setup::Setup;
use openspindle_nc::numbers::round_millimetres;

use super::params::{SingleSurfaceParams, SingleSurfaceSpecs};

/// The middle of the work area on the bed.
pub fn work_area_middle(area: &Rect) -> XY {
    let [x, y] = rect_center(area);
    [round_millimetres(x), round_millimetres(y)]
}

/// The touch point in the middle of the work area, anchored; None when the setup has no anchors.
pub fn center_single_surface(
    area: &Rect,
    anchors: &[Point],
    current: &ProbePlacement,
    last: Option<&AnchorPlacement>,
) -> Option<AnchorPlacement> {
    anchor_placement_at(work_area_middle(area), anchors, current, last)
}

/// A new touch-off's parameters for a setup: the method's defaults, touching the middle of the
/// area its job cuts (its stock when it machines nothing), relative to a stored anchor. Without
/// anchors or a work area it touches at the probe position.
pub fn setup_single_surface_params(
    plate: &Setup,
    parameters: &SingleSurfaceSpecs,
    machining: &SetupMachining<'_>,
) -> SingleSurfaceParams {
    let values = defaults_of(parameters);
    let params = SingleSurfaceParams {
        probe_travel: values.probe_travel,
        clearance: values.clearance,
        placement: ProbePlacement::probe_position(),
        override_wcs: true,
    };
    let Ok(found) = machining.work_area() else { return params };
    match center_single_surface(&found.area, &placement_anchors(plate), &params.placement, None) {
        Some(placement) => SingleSurfaceParams { placement: ProbePlacement::Anchor(placement), ..params },
        None => params,
    }
}
