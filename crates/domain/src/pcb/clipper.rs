//! The Clipper2 calls the mask paths make, made as clipper2-ts makes them: decimal paths go onto
//! the integer grid at `10^precision`, halves rounding up, through C++ Clipper2 2.0.1 (the version
//! clipper2-ts follows), and back. Where a union's edges fall decides which loop an opening's
//! first is, so an older Clipper's results would reorder the openings.

use clipper2_sys::{
    ClipType, Clipper64, ClipperOffset, EndType, FillRule, JoinType, Path64, Paths64, Point64,
    PointInPolygonResult,
};
use openspindle_nc::numbers::round_half_up;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PointD {
    pub x: f64,
    pub y: f64,
}

pub type PathD = Vec<PointD>;
pub type PathsD = Vec<PathD>;

fn scale_of(precision: i32) -> f64 {
    10f64.powi(precision)
}

fn point64(point: PointD, scale: f64) -> Point64 {
    Point64::new(round_half_up(point.x * scale) as i64, round_half_up(point.y * scale) as i64)
}

fn path64(path: &PathD, scale: f64) -> Path64 {
    Path64::new(path.iter().map(|point| point64(*point, scale)).collect::<Vec<_>>())
}

fn paths64(paths: &PathsD, scale: f64) -> Paths64 {
    Paths64::new(paths.iter().map(|path| path64(path, scale)).collect::<Vec<_>>())
}

fn paths_d(paths: impl IntoIterator<Item = Path64>, inverse: f64) -> PathsD {
    paths
        .into_iter()
        .map(|path| {
            path.iter()
                .map(|point| PointD { x: point.x as f64 * inverse, y: point.y as f64 * inverse })
                .collect()
        })
        .collect()
}

/// `unionD(subject, [], EvenOdd, precision)`.
pub fn union_even_odd(subject: &PathsD, precision: i32) -> PathsD {
    let scale = scale_of(precision);
    let mut clipper = Clipper64::new();
    clipper.add_subject(&paths64(subject, scale));
    let solution = clipper.execute(ClipType::Union, FillRule::EvenOdd);
    paths_d(solution.iter_closed(), 1.0 / scale)
}

/// `inflatePathsD(paths, delta, Round, Polygon, miterLimit, precision, arcTolerance)`.
pub fn inflate_round(
    paths: &PathsD,
    delta: f64,
    miter_limit: f64,
    precision: i32,
    arc_tolerance: f64,
) -> PathsD {
    let scale = scale_of(precision);
    let mut offset = ClipperOffset::new(miter_limit, scale * arc_tolerance, false, false);
    offset.add_paths(&paths64(paths, scale), JoinType::RoundJoin, EndType::PolygonEnd);
    paths_d(offset.execute(delta * scale).iter(), 1.0 / scale)
}

/// `areaD`: positive for a path going anticlockwise (y up).
pub fn area(path: &PathD) -> f64 {
    let Some(mut previous) = path.last().copied() else { return 0.0 };
    if path.len() < 3 {
        return 0.0;
    }
    let mut sum = 0.0;
    for point in path {
        sum += (previous.y + point.y) * (previous.x - point.x);
        previous = *point;
    }
    sum * 0.5
}

/// Whether `point` is inside or on `path` (`pointInPolygonD(point, path, precision)` isn't
/// IsOutside).
pub fn inside(point: PointD, path: &PathD, precision: i32) -> bool {
    let scale = scale_of(precision);
    path64(path, scale).point_in_polygon(point64(point, scale)) != PointInPolygonResult::Outside
}
