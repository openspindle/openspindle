//! Arcs: the planes they turn in and their tessellation.

use std::f64::consts::PI;

use super::source::EPSILON;
use super::types::{BlockWords, Point3};

pub(super) fn length(a: &Point3, b: &Point3) -> f64 {
    let (x, y, z) = (b[0] - a[0], b[1] - a[1], b[2] - a[2]);
    (x * x + y * y + z * z).sqrt()
}

pub(super) fn arc_sweep(start_angle: f64, end_angle: f64, clockwise: bool) -> f64 {
    let mut sweep = end_angle - start_angle;
    if clockwise {
        while sweep >= -EPSILON {
            sweep -= PI * 2.0;
        }
    } else {
        while sweep <= EPSILON {
            sweep += PI * 2.0;
        }
    }
    sweep
}

/// A plane arcs turn in (G17, G18, G19): the two axes an arc turns through, the axis along its
/// normal, which it moves along as a helix, and the words that offset its centre along the
/// first two. Turning from the first axis to the second is counterclockwise seen from the
/// normal's positive end, as RS-274 has it: in G18 that is Z to X, which the Z1 firmware follows
/// by reversing its X-to-Z arcs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArcPlane {
    /// G17, G18 or G19.
    pub code: u8,
    pub axes: [usize; 3],
    pub centre: [char; 2],
}

/// The planes arcs turn in, G17, G18 and G19 (`ARC_PLANES[code]` is `arc_plane(code)`).
pub const ARC_PLANES: [ArcPlane; 3] = [
    ArcPlane { code: 17, axes: [0, 1, 2], centre: ['I', 'J'] },
    ArcPlane { code: 18, axes: [2, 0, 1], centre: ['K', 'I'] },
    ArcPlane { code: 19, axes: [1, 2, 0], centre: ['J', 'K'] },
];

/// The plane of G17, G18 or G19; None for another code.
pub fn arc_plane(code: u8) -> Option<&'static ArcPlane> {
    ARC_PLANES.iter().find(|plane| plane.code == code)
}

/// The centre of an arc given by its radius, in its plane's two axes: of the two circles through
/// both ends, the one on which the arc turns the short way, or the long way for a negative
/// radius. None when the ends are one point or further apart than the diameter.
pub fn radius_arc_centre(
    start: &Point3,
    end: &Point3,
    signed_radius: f64,
    clockwise: bool,
    plane: &ArcPlane,
) -> Option<[f64; 2]> {
    let [u, v, _] = plane.axes;
    let radius = signed_radius.abs();
    let du = end[u] - start[u];
    let dv = end[v] - start[v];
    let chord = du.hypot(dv);
    if chord < EPSILON || radius < chord / 2.0 - EPSILON {
        return None;
    }
    let height = (radius * radius - (chord * chord) / 4.0).max(0.0).sqrt();
    let mid_u = (start[u] + end[u]) / 2.0;
    let mid_v = (start[v] + end[v]) / 2.0;
    // A chord far below the radius rounds both sweeps to a full turn.
    [1.0, -1.0].into_iter().find_map(|side: f64| {
        let cu = mid_u - (side * height * dv) / chord;
        let cv = mid_v + (side * height * du) / chord;
        let sweep =
            arc_sweep((start[v] - cv).atan2(start[u] - cu), (end[v] - cv).atan2(end[u] - cu), clockwise);
        let fits =
            if signed_radius >= 0.0 { sweep.abs() <= PI + EPSILON } else { sweep.abs() >= PI - EPSILON };
        fits.then_some([cu, cv])
    })
}

/// Tessellate an arc in its plane, with helical interpolation along the plane's normal. None for
/// an invalid arc, which is omitted: both R and centre offsets, neither, a radius its endpoints
/// cannot share, or a full circle by R.
pub(super) fn arc_points(
    start: &Point3,
    end: &Point3,
    clockwise: bool,
    words: &BlockWords,
    scale: f64,
    plane: &ArcPlane,
) -> Option<Vec<Point3>> {
    let [u, v, w] = plane.axes;
    let [offset_u, offset_v] = plane.centre;
    let offsets = words.has(offset_u) || words.has(offset_v);
    let (center_u, center_v) = match words.get('R') {
        Some(_) if offsets => return None,
        Some(radius) => {
            let [cu, cv] = radius_arc_centre(start, end, radius * scale, clockwise, plane)?;
            (cu, cv)
        }
        None if offsets => (
            start[u] + words.get(offset_u).unwrap_or(0.0) * scale,
            start[v] + words.get(offset_v).unwrap_or(0.0) * scale,
        ),
        None => return None,
    };

    let radius = (start[u] - center_u).hypot(start[v] - center_v);
    let end_radius = (end[u] - center_u).hypot(end[v] - center_v);
    if radius < EPSILON || (radius - end_radius).abs() > 0.02f64.max(radius * 0.001) {
        return None;
    }
    let start_angle = (start[v] - center_v).atan2(start[u] - center_u);
    let sweep = arc_sweep(start_angle, (end[v] - center_v).atan2(end[u] - center_u), clockwise);
    // At most 3° per segment, also aiming for <0.5mm chords on ordinary toolpaths.
    let steps = 4_096f64
        .min(2f64.max((sweep.abs() / (PI / 60.0)).ceil()).max(((sweep.abs() * radius) / 0.5).ceil()))
        as usize;
    Some(
        (0..steps)
            .map(|index| {
                if index == steps - 1 {
                    return *end;
                }
                let fraction = (index + 1) as f64 / steps as f64;
                let angle = start_angle + sweep * fraction;
                let mut point = [0.0; 3];
                point[u] = center_u + angle.cos() * radius;
                point[v] = center_v + angle.sin() * radius;
                point[w] = start[w] + (end[w] - start[w]) * fraction;
                point
            })
            .collect(),
    )
}
