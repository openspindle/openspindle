//! A new height grid fitted to its setup.

use crate::compile::toolpath_bounds::SetupMachining;
use crate::geometry::rect::{Rect, rect_size};
use crate::models::composition::Point;
use crate::probing::parameters::defaults_of;
use crate::probing::placement::{AnchorPlacement, ProbePlacement, anchor_placement_at, placement_anchors};
use crate::setup::setup::Setup;
use openspindle_nc::numbers::round_millimetres;

use super::params::{GridParams, GridSpecs};

/// A grid's size and where it starts.
#[derive(Debug, Clone, PartialEq)]
pub struct GridFit {
    pub size: [f64; 2],
    pub placement: ProbePlacement,
}

/// `value` within `min` and `max`; NaN where it is.
fn clamp(value: f64, min: f64, max: f64) -> f64 {
    if value.is_nan() { value } else { value.max(min).min(max) }
}

/// The grid that covers the work area, within the sizes the method takes: its size, and its
/// start at the area's lower-left corner when the setup has anchors. Without anchors the
/// placement stays as it is.
pub fn fit_grid(
    area: &Rect,
    anchors: &[Point],
    current: &ProbePlacement,
    last: Option<&AnchorPlacement>,
    specs: &GridSpecs,
) -> GridFit {
    let extent = rect_size(area);
    let fit =
        |axis: usize| clamp(round_millimetres(extent[axis]), specs.size[axis].min, specs.size[axis].max);
    GridFit {
        size: [fit(0), fit(1)],
        placement: anchor_placement_at(area.min, anchors, current, last)
            .map_or_else(|| current.clone(), ProbePlacement::Anchor),
    }
}

/// A new height grid's parameters for a setup: the grid over the area its job cuts (its stock
/// when it machines nothing), starting at a stored anchor when the setup has them. Without a work
/// area it takes the method's defaults at the probe position.
pub fn setup_grid_params(
    plate: &Setup,
    parameters: &GridSpecs,
    machining: &SetupMachining<'_>,
) -> GridParams {
    let values = defaults_of(parameters);
    let params = GridParams {
        size: values.size,
        points: values.points,
        clearance: values.clearance,
        placement: ProbePlacement::probe_position(),
        review_after_probe: true,
    };
    let Ok(found) = machining.work_area() else { return params };
    let fit = fit_grid(&found.area, &placement_anchors(plate), &params.placement, None, parameters);
    GridParams { size: fit.size, placement: fit.placement, ..params }
}
