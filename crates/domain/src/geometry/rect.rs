//! Axis-aligned rectangles and boxes.

use serde::{Deserialize, Serialize};

use super::frame::{Vec2, XY, XYZ, plus};
use super::millimetres::EPSILON;
use openspindle_nc::numbers::{nan_max, nan_min};

/// An axis-aligned rectangle between its lowest and highest corner.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub min: XY,
    pub max: XY,
}

/// An axis-aligned box between its lowest and highest corner.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Box3 {
    pub min: XYZ,
    pub max: XYZ,
}

/// A point as the rectangle it is, for `contains`.
impl From<XY> for Rect {
    fn from(point: XY) -> Self {
        Self { min: point, max: point }
    }
}

impl From<&Rect> for Rect {
    fn from(rect: &Rect) -> Self {
        *rect
    }
}

/// The rectangle of a size from a corner: its lowest when the size is positive.
pub fn rect_at(corner: XY, size: Vec2) -> Rect {
    let far = plus(corner, size);
    Rect {
        min: [nan_min(corner[0], far[0]), nan_min(corner[1], far[1])],
        max: [nan_max(corner[0], far[0]), nan_max(corner[1], far[1])],
    }
}

/// A rectangle's extent in X and Y.
pub fn rect_size(rect: &Rect) -> Vec2 {
    [rect.max[0] - rect.min[0], rect.max[1] - rect.min[1]]
}

/// A rectangle's middle.
pub fn rect_center(rect: &Rect) -> XY {
    [(rect.min[0] + rect.max[0]) / 2.0, (rect.min[1] + rect.max[1]) / 2.0]
}

/// A box's footprint in X and Y.
pub fn box_rect(bounds: &Box3) -> Rect {
    Rect { min: [bounds.min[0], bounds.min[1]], max: [bounds.max[0], bounds.max[1]] }
}

/// Whether a point or a rectangle lies within a rectangle, its edges included, to `EPSILON`.
pub fn contains(outer: &Rect, inner: impl Into<Rect>) -> bool {
    contains_within(outer, inner, EPSILON)
}

/// Whether a point or a rectangle lies within a rectangle, its edges included, to `tolerance`.
pub fn contains_within(outer: &Rect, inner: impl Into<Rect>, tolerance: f64) -> bool {
    let Rect { min, max } = inner.into();
    min[0] >= outer.min[0] - tolerance
        && min[1] >= outer.min[1] - tolerance
        && max[0] <= outer.max[0] + tolerance
        && max[1] <= outer.max[1] + tolerance
}

/// A rectangle in another frame: the bounds of its corners there.
pub fn map_rect(rect: &Rect, transform: impl Fn(XY) -> XY) -> Rect {
    let low = transform(rect.min);
    let high = transform(rect.max);
    Rect {
        min: [nan_min(low[0], high[0]), nan_min(low[1], high[1])],
        max: [nan_max(low[0], high[0]), nan_max(low[1], high[1])],
    }
}

/// The smallest rectangle around points; None for none.
pub fn bounds_of(points: impl IntoIterator<Item = XY>) -> Option<Rect> {
    let mut min: Option<XY> = None;
    let mut max = [f64::NEG_INFINITY; 2];
    for [x, y] in points {
        min = Some(match min {
            Some(min) => [nan_min(min[0], x), nan_min(min[1], y)],
            None => [x, y],
        });
        max = [nan_max(max[0], x), nan_max(max[1], y)];
    }
    min.map(|min| Rect { min, max })
}
