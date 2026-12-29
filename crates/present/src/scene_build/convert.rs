//! Conversions from the ports' data to the scene's, shared by the layers.

use std::sync::Arc;

use glam::{Mat4, Vec3};
use openspindle_mesh::Aabb;
use openspindle_ports::{BoundingBox, Frame3, ModelRef};
use openspindle_scene::{LineStyle, Segment};

use super::SceneSources;

/// A frame as a matrix: its axes the columns of its turn, then moved to its origin.
pub fn frame_matrix(frame: &Frame3) -> Mat4 {
    let column = |v: [f64; 3]| Vec3::new(v[0] as f32, v[1] as f32, v[2] as f32);
    let [x, y, z] = frame.columns().map(column);
    Mat4::from_cols(x.extend(0.0), y.extend(0.0), z.extend(0.0), column(frame.origin).extend(1.0))
}

pub(super) fn aabb(bounds: &BoundingBox) -> Aabb {
    let v = |p: [f64; 3]| Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32);
    Aabb::new(v(bounds.min), v(bounds.max))
}

pub(super) fn point(x: f64, y: f64, z: f64) -> Vec3 {
    Vec3::new(x as f32, y as f32, z as f32)
}

pub(super) fn f64_point(p: [f32; 3]) -> [f64; 3] {
    p.map(f64::from)
}

pub(super) fn arc_id<T: ?Sized>(arc: &Arc<T>) -> usize {
    Arc::as_ptr(arc).cast::<()>() as usize
}

pub(super) fn mesh_id(sources: &dyn SceneSources, model: &ModelRef) -> usize {
    sources.mesh(model).map_or(0, arc_id)
}

pub(super) trait Normalised {
    /// The same box with `min` nowhere above `max`.
    fn normalised(&self) -> Self;
}

impl Normalised for BoundingBox {
    fn normalised(&self) -> Self {
        let lo = [0, 1, 2].map(|i| self.min[i].min(self.max[i]));
        let hi = [0, 1, 2].map(|i| self.min[i].max(self.max[i]));
        BoundingBox::new(lo, hi)
    }
}

/// The most dashes one side of a dashed line is drawn with; a longer side is drawn whole.
const MAX_DASHES: f64 = 100_000.0;

/// The polyline through `corners` as dashes `dash` long with `gap` between them, the pattern
/// running on across corners. Each
/// side starts where the pattern stands after the sides before it (its phase, in f64, under one
/// period) and has a counted number of dashes, at most `MAX_DASHES` + 2, so every side ends
/// however long the sides before it were: a phase carried along in f32 could stop a hair short
/// of the period and never move on, which hung the app. Without a pattern (a period that is not
/// a positive length) the line is drawn whole.
pub(super) fn dashed(corners: &[Vec3], dash: f32, gap: f32, style: LineStyle, out: &mut Vec<Segment>) {
    let (dash, period) = (f64::from(dash), f64::from(dash + gap));
    let patterned = period > 0.0 && period.is_finite();
    let mut phase = 0.0_f64;
    for pair in corners.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let length = f64::from(a.distance(b));
        if !length.is_finite() || length <= f64::from(f32::EPSILON) {
            continue;
        }
        if !patterned || length / period > MAX_DASHES {
            out.push(Segment { start: a, end: b, style, pick: None });
        } else {
            let dir = (b - a) / length as f32;
            let at = |along: f64| a + dir * along as f32;
            // The dashes that start before the side's end, the first `phase` before its start.
            let count = ((phase + length) / period).ceil() as u64;
            for index in 0..count {
                let start = index as f64 * period - phase;
                let (from, to) = (start.max(0.0), (start + dash).min(length));
                if to > from {
                    out.push(Segment { start: at(from), end: at(to), style, pick: None });
                }
            }
        }
        if patterned {
            phase = (phase + length).rem_euclid(period);
        }
    }
}
