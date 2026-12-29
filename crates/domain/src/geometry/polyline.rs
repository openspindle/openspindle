//! Polylines simplified within a tolerance (Ramer–Douglas–Peucker): the vertices a polyline
//! keeps so that every vertex it drops lies within the tolerance of the segment that replaces it.

use std::ops::Range;

use super::vec3::{cross, dot, length, minus};
use crate::primitives::Point3;

/// How far `point` is from the segment `a`–`b` (from `a` where the two are one point).
fn distance_to_segment(point: Point3, a: Point3, b: Point3) -> f64 {
    let along = minus(b, a);
    let span = dot(along, along);
    let off = minus(point, a);
    if span <= f64::EPSILON {
        return length(off);
    }
    let t = dot(off, along) / span;
    if t <= 0.0 {
        return length(off);
    }
    if t >= 1.0 {
        return length(minus(point, b));
    }
    length(cross(along, off)) / span.sqrt()
}

/// The indices of the vertices of `points` that the polyline keeps within `tolerance`, rising:
/// the first and the last always, and every vertex farther than `tolerance` from the segment
/// between the kept vertices around it.
pub fn simplify(points: &[Point3], tolerance: f64) -> Vec<usize> {
    let n = points.len();
    if n <= 2 {
        return (0..n).collect();
    }
    let mut keep = vec![false; n];
    keep[0] = true;
    keep[n - 1] = true;
    let mut spans = vec![(0, n - 1)];
    while let Some((first, last)) = spans.pop() {
        let farthest = (first + 1..last)
            .map(|i| (i, distance_to_segment(points[i], points[first], points[last])))
            .max_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((at, distance)) = farthest
            && distance > tolerance
        {
            keep[at] = true;
            spans.push((first, at));
            spans.push((at, last));
        }
    }
    (0..n).filter(|&i| keep[i]).collect()
}

/// Moves `from[i]` → `to[i]`, simplified within `tolerance`: runs of moves, each starting where
/// the one before ends and `joins` (of the move before and the move) holds, each run a polyline
/// (`simplify`). The moves each kept segment stands for, in order, together every move.
pub fn simplify_moves(
    from: &[Point3],
    to: &[Point3],
    joins: impl Fn(usize, usize) -> bool,
    tolerance: f64,
) -> Vec<Range<usize>> {
    let n = from.len().min(to.len());
    let mut out = Vec::new();
    let mut start = 0;
    while start < n {
        let mut end = start + 1;
        while end < n && from[end] == to[end - 1] && joins(end - 1, end) {
            end += 1;
        }
        // The run's polyline: where its first move starts, then where each move ends.
        let points: Vec<Point3> =
            std::iter::once(from[start]).chain(to[start..end].iter().copied()).collect();
        let kept = simplify(&points, tolerance);
        // Kept vertex k (after the first) is where move start + k - 1 ends.
        out.extend(kept.windows(2).map(|pair| start + pair[0]..start + pair[1]));
        start = end;
    }
    out
}
