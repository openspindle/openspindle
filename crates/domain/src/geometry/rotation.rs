//! Frames: where a thing's own coordinates are in what it is placed in, as an origin and three
//! axes (coordinate-model.md). The one place turns are worked out. Euler angles (XYZ, degrees,
//! R = Rx · Ry · Rz) are only how the UI's fields show and take a turn: `Frame3::euler_angles`
//! shows it, `Frame3::euler` converts a typed one once. Files and commands carry the axes.

use serde::{Deserialize, Serialize};

use crate::geometry::vec3::{cross, dot, minus};
use crate::primitives::Point3;
use openspindle_nc::numbers::format_millimetres;
use openspindle_nc::numbers::{fixed, parse_number};

/// The sine and cosine of `degrees`, exact for whole quarter turns, where the float functions
/// leave noise (sin 180° is 1.2e-16).
pub fn sin_cos_degrees(degrees: f64) -> (f64, f64) {
    let quarters = degrees / 90.0;
    if quarters.is_finite() && quarters.fract() == 0.0 {
        return match quarters.rem_euclid(4.0) as u8 {
            0 => (0.0, 1.0),
            1 => (1.0, 0.0),
            2 => (0.0, -1.0),
            _ => (-1.0, 0.0),
        };
    }
    degrees.to_radians().sin_cos()
}

/// A frame: a point `p` of it is at `origin + p.x x + p.y y + p.z z` in the frame it is in (the
/// bed's, a fixture's, a part's work coordinates).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Frame3 {
    pub origin: Point3,
    pub x: Point3,
    pub y: Point3,
    pub z: Point3,
}

impl Default for Frame3 {
    fn default() -> Self {
        Self::IDENTITY
    }
}

fn is_zero(point: &Point3) -> bool {
    point.iter().all(|value| *value == 0.0)
}

/// A point to the micrometre, as the log shows it: "(x, y, z)".
pub fn point_text(point: Point3) -> String {
    format!("({:.3}, {:.3}, {:.3})", point[0], point[1], point[2])
}

impl std::fmt::Display for Frame3 {
    /// "origin (x, y, z) x (…) y (…) z (…)", to the micrometre, for the log.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "origin {} x {} y {} z {}",
            point_text(self.origin),
            point_text(self.x),
            point_text(self.y),
            point_text(self.z)
        )
    }
}

impl Frame3 {
    pub const IDENTITY: Self =
        Self { origin: [0.0; 3], x: [1.0, 0.0, 0.0], y: [0.0, 1.0, 0.0], z: [0.0, 0.0, 1.0] };

    /// Unturned, its origin at `origin`.
    pub const fn at(origin: Point3) -> Self {
        Self { origin, ..Self::IDENTITY }
    }

    /// Turned by Euler XYZ degrees (R = Rx · Ry · Rz), its origin at 0.
    pub fn euler(rotation: Point3) -> Self {
        if is_zero(&rotation) {
            return Self::IDENTITY;
        }
        let [(sx, cx), (sy, cy), (sz, cz)] = rotation.map(sin_cos_degrees);
        let rows = [
            [cy * cz, -cy * sz, sy],
            [sx * sy * cz + cx * sz, cx * cz - sx * sy * sz, -sx * cy],
            [sx * sz - cx * sy * cz, cx * sy * sz + sx * cz, cx * cy],
        ];
        let column = |c: usize| [rows[0][c], rows[1][c], rows[2][c]];
        Self { origin: [0.0; 3], x: column(0), y: column(1), z: column(2) }
    }

    /// Its turn as Euler XYZ degrees.
    pub fn euler_angles(&self) -> Point3 {
        let m = |row: usize, column: usize| [self.x, self.y, self.z][column][row];
        let y = m(0, 2).clamp(-1.0, 1.0).asin();
        let (x, z) = match m(0, 2).abs() < 0.999_999_9 {
            true => ((-m(1, 2)).atan2(m(2, 2)), (-m(0, 1)).atan2(m(0, 0))),
            false => (m(2, 1).atan2(m(1, 1)), 0.0),
        };
        [x, y, z].map(|angle| angle.to_degrees() + 0.0)
    }

    /// The same turn, its origin at `origin`.
    pub fn with_origin(self, origin: Point3) -> Self {
        Self { origin, ..self }
    }

    /// The same turn, its origin at 0: its axes alone.
    pub fn axes(&self) -> Self {
        self.with_origin([0.0; 3])
    }

    /// The same, moved by `delta` in the frame it is in.
    pub fn moved(&self, delta: Point3) -> Self {
        self.with_origin([0, 1, 2].map(|i| self.origin[i] + delta[i]))
    }

    /// A point of it in the frame it is in.
    pub fn apply(&self, p: Point3) -> Point3 {
        let turned = self.turn(p);
        [0, 1, 2].map(|i| self.origin[i] + turned[i])
    }

    /// A direction of it in the frame it is in.
    pub fn turn(&self, v: Point3) -> Point3 {
        [0, 1, 2].map(|i| v[0] * self.x[i] + v[1] * self.y[i] + v[2] * self.z[i])
    }

    /// A direction of the frame it is in, in its axes (the inverse of `turn`).
    pub fn unturn(&self, v: Point3) -> Point3 {
        [dot(self.x, v), dot(self.y, v), dot(self.z, v)]
    }

    /// A point of the frame it is in, in its own coordinates (the inverse of `apply`).
    pub fn local(&self, p: Point3) -> Point3 {
        self.unturn([0, 1, 2].map(|i| p[i] - self.origin[i]))
    }

    /// `inner`, a frame in this one, in the frame this one is in.
    pub fn compose(&self, inner: &Frame3) -> Frame3 {
        Frame3 {
            origin: self.apply(inner.origin),
            x: self.turn(inner.x),
            y: self.turn(inner.y),
            z: self.turn(inner.z),
        }
    }

    /// The frame the one it is in is, in it: `inverse().apply(apply(p)) == p`.
    pub fn inverse(&self) -> Frame3 {
        let axes = Frame3 {
            origin: [0.0; 3],
            x: [self.x[0], self.y[0], self.z[0]],
            y: [self.x[1], self.y[1], self.z[1]],
            z: [self.x[2], self.y[2], self.z[2]],
        };
        axes.with_origin(axes.turn(self.origin).map(|value| -value + 0.0))
    }

    /// The same, its axes' float noise about −1, 0 and 1 taken out (each within a trillionth of
    /// one of them is it), so quarter turns and turns undone come out exact.
    pub fn snapped(&self) -> Self {
        let snap = |value: f64| {
            let exact = value.round();
            match (value - exact).abs() < 1e-12 && exact.abs() <= 1.0 {
                true => exact + 0.0,
                false => value,
            }
        };
        Self { x: self.x.map(snap), y: self.y.map(snap), z: self.z.map(snap), ..*self }
    }

    /// Whether its axes are the frame's it is in (it may be moved).
    pub fn is_unturned(&self) -> bool {
        self.x == Self::IDENTITY.x && self.y == Self::IDENTITY.y && self.z == Self::IDENTITY.z
    }

    /// Its axes, the columns of its turn.
    pub fn columns(&self) -> [Point3; 3] {
        [self.x, self.y, self.z]
    }

    /// Whether it only turns and moves: its axes unit vectors at right angles, right-handed
    /// (a mirrored frame would turn a model inside out), within float noise.
    pub fn is_rigid(&self) -> bool {
        let near = |a: f64, b: f64| (a - b).abs() < 1e-6;
        let [x, y, z] = self.columns();
        let expected_z = cross(x, y);
        near(dot(x, x), 1.0)
            && near(dot(y, y), 1.0)
            && near(dot(x, y), 0.0)
            && (0..3).all(|i| near(expected_z[i], z[i]))
    }
}

/// Millimetres to the nanometre, without float noise or −0: the one rounding of positions.
pub fn round_nm(value: f64) -> f64 {
    parse_number(&fixed(value, 6)) + 0.0
}

/// How far two points that are the same may be apart, mm: ten micrometres, what the markers'
/// three decimals and the library's four leave, with room.
pub const SEAT_TOLERANCE: f64 = 0.01;

fn distance(a: Point3, b: Point3) -> f64 {
    let d = minus(a, b);
    dot(d, d).sqrt()
}

fn middle(a: Point3, b: Point3) -> Point3 {
    [0, 1, 2].map(|i| (a[i] + b[i]) / 2.0)
}

/// Why two points do not go onto two others by a turn about Z and a move.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Misfit {
    /// They are not as far apart: their distances, mm.
    Apart { from: f64, to: f64 },
    /// One is higher than the other by more, or less: their heights apart, mm.
    Level { from: f64, to: f64 },
    /// They are too close together to give a turn.
    Together,
}

impl Misfit {
    /// What it means, of `what` (the points, as a notice names them).
    pub fn text(&self, what: &str) -> String {
        let number = |value: f64| format_millimetres(parse_number(&fixed(value, 3)) + 0.0);
        match self {
            Misfit::Apart { from, to } => {
                format!("{what} are {} mm apart there but {} mm apart here", number(*from), number(*to))
            }
            Misfit::Level { from, to } => format!(
                "{what} are {} mm apart in height there but {} mm apart here",
                number(*from),
                number(*to)
            ),
            Misfit::Together => format!("{what} are too close together to line it up by"),
        }
    }
}

/// The turn about Z and the move that put `from`'s two points on `to`'s: the first's middle on
/// the second's, the line between them along the other's. Refused when they are not as far
/// apart, not as far apart in height, or too close together (within `SEAT_TOLERANCE`).
pub fn fit_about_z(from: [Point3; 2], to: [Point3; 2]) -> Result<Frame3, Misfit> {
    let (a, b) = (minus(from[1], from[0]), minus(to[1], to[0]));
    let (apart_from, apart_to) = (distance(from[0], from[1]), distance(to[0], to[1]));
    if (apart_from - apart_to).abs() > SEAT_TOLERANCE {
        return Err(Misfit::Apart { from: apart_from, to: apart_to });
    }
    if (a[2] - b[2]).abs() > SEAT_TOLERANCE {
        return Err(Misfit::Level { from: a[2], to: b[2] });
    }
    if a[0].hypot(a[1]) <= SEAT_TOLERANCE {
        return Err(Misfit::Together);
    }
    let turn = (b[1].atan2(b[0]) - a[1].atan2(a[0])).to_degrees();
    let axes = Frame3::euler([0.0, 0.0, turn]).snapped();
    let moved = axes.turn(middle(from[0], from[1]));
    let target = middle(to[0], to[1]);
    Ok(axes.with_origin(minus(target, moved)))
}
