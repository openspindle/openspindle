//! Where a design cuts: the extent of a program's cutting moves, and the
//! work area probing fits to on the stock.

use serde::{Deserialize, Serialize};

use crate::geometry::frame::XY;
use crate::geometry::rect::Rect;
use crate::primitives::Point3;
use crate::setup::setup::Setup;
use crate::tools::tool_numbers::ToolNumbers;
use openspindle_nc::gcode::{GCodeSegment, parse_gcode};
use openspindle_nc::numbers::{fixed, parse_number};

/// Where a design cuts: the extent of its cutting moves, in work coordinates (from the work origin).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ToolpathBounds {
    pub min: Point3,
    pub max: Point3,
}

/// The toolpath bounds, or why there are none.
pub type ToolpathBoundsResult = Result<ToolpathBounds, String>;

/// A position on the bed, X and Y in millimetres.
pub type BedXY = XY;
/// Where probing works: the toolpath bounds on the bed, within the stock.
pub type WorkArea = Rect;

/// What a work area is: where the setup cuts, or the stock of a setup that machines nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WorkAreaCovers {
    Cuts,
    Stock,
}

/// A work area, and what it covers.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CoveredWorkArea {
    pub area: WorkArea,
    pub covers: WorkAreaCovers,
}

/// The work area, or why there is none.
pub type WorkAreaResult = Result<CoveredWorkArea, String>;

/// Feed moves cut, except those of the machine's probes (`numbers`) and probing, such as a tool's
/// touches on a tool setter: rapids and probe moves travel.
pub fn cuts(numbers: &ToolNumbers, segment: &GCodeSegment) -> bool {
    let tool = segment.tool;
    let probe = numbers.is_probe((tool.fract() == 0.0).then_some(tool as i64));
    !segment.rapid && !probe && !segment.probing
}

fn unite(a: &ToolpathBounds, b: &ToolpathBounds) -> ToolpathBounds {
    ToolpathBounds {
        min: [0, 1, 2].map(|axis| a.min[axis].min(b.min[axis])),
        max: [0, 1, 2].map(|axis| a.max[axis].max(b.max[axis])),
    }
}

/// The extent of a program's cutting moves, in its own coordinates; None without any. The point
/// a program starts from is the preview's assumption, not a position it moves to, so the first
/// move's start does not count. (The keeps the last 32 programs' bounds by NC text; callers
/// here keep what they measure.)
pub fn cutting_bounds(numbers: &ToolNumbers, nc: &str) -> Option<ToolpathBounds> {
    let program = parse_gcode(nc, None, None);
    let mut bounds: Option<ToolpathBounds> = None;
    for (index, segment) in program.segments.iter().enumerate() {
        if !cuts(numbers, segment) {
            continue;
        }
        let ends: &[Point3] = if index > 0 { &[segment.start, segment.end] } else { &[segment.end] };
        for point in ends {
            let own = ToolpathBounds { min: *point, max: *point };
            bounds = Some(match bounds {
                Some(bounds) => unite(&bounds, &own),
                None => own,
            });
        }
    }
    bounds
}

/// Where a setup's machining operations cut together: the cutting bounds of their programs, each
/// measured from its own NC (None for an operation without NC), on a machine of `numbers`.
pub fn toolpath_bounds_of(numbers: &ToolNumbers, programs: &[Option<String>]) -> ToolpathBoundsResult {
    if programs.is_empty() {
        return Err("The setup has no machining operations.".to_owned());
    }
    let mut bounds: Option<ToolpathBounds> = None;
    for nc in programs {
        if let Some(own) = nc.as_deref().and_then(|nc| cutting_bounds(numbers, nc)) {
            bounds = Some(match bounds {
                Some(bounds) => unite(&bounds, &own),
                None => own,
            });
        }
    }
    bounds.ok_or_else(|| "The setup's machining operations have no cutting moves.".to_owned())
}

// Hundredths outwards; the nudge keeps 12.35 from reading as 12.349999….
fn down(value: f64) -> f64 {
    parse_number(&fixed((value * 100.0 + 1e-6).floor() / 100.0, 2))
}

fn up(value: f64) -> f64 {
    parse_number(&fixed((value * 100.0 - 1e-6).ceil() / 100.0, 2))
}

/// Bounds rounded outwards to hundredths of a millimetre, for NC words and messages.
pub fn round_outward(bounds: &ToolpathBounds) -> ToolpathBounds {
    ToolpathBounds { min: bounds.min.map(down), max: bounds.max.map(up) }
}

/// Toolpath bounds on the bed (placed at the work origin) within the stock as placed, rounded
/// outwards to hundredths without leaving the stock: where the probing operations fit their grid
/// and touch point.
pub fn work_area_on_stock(bounds: &ToolpathBounds, plate: &Setup) -> WorkAreaResult {
    let ToolpathBounds { min, max } = bounds;
    let [origin_x, origin_y, _] = plate.work_origin().map_err(|problem| problem.to_string())?;
    let mut low: BedXY = [down(min[0] + origin_x), down(min[1] + origin_y)];
    let mut high: BedXY = [up(max[0] + origin_x), up(max[1] + origin_y)];
    if let Some(stock) = plate.stock_box() {
        low = [low[0].max(stock.min[0]), low[1].max(stock.min[1])];
        high = [high[0].min(stock.max[0]), high[1].min(stock.max[1])];
        if low[0] > high[0] || low[1] > high[1] {
            return Err("The cutting moves are off the stock as placed.".to_owned());
        }
    }
    Ok(CoveredWorkArea { area: Rect { min: low, max: high }, covers: WorkAreaCovers::Cuts })
}

/// The whole stock as placed, rounded outwards: the work area of a setup that machines nothing.
pub fn stock_work_area(plate: &Setup) -> WorkAreaResult {
    let Some(stock) = plate.stock_box() else {
        return Err("The setup has no machining operations and no stock.".to_owned());
    };
    Ok(CoveredWorkArea {
        area: Rect {
            min: [down(stock.min[0]), down(stock.min[1])],
            max: [up(stock.max[0]), up(stock.max[1])],
        },
        covers: WorkAreaCovers::Stock,
    })
}
