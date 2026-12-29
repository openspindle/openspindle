//! Vectors of three numbers, the one set of their arithmetic (a point or a direction, mm or unit).

use crate::primitives::Point3;

pub fn dot(a: Point3, b: Point3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub fn cross(a: Point3, b: Point3) -> Point3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

pub fn minus(a: Point3, b: Point3) -> Point3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub fn plus(a: Point3, b: Point3) -> Point3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

pub fn scaled(a: Point3, factor: f64) -> Point3 {
    a.map(|value| value * factor)
}

pub fn length(a: Point3) -> f64 {
    dot(a, a).sqrt()
}

/// `a` at length 1; `a` is not 0.
pub fn unit(a: Point3) -> Point3 {
    scaled(a, 1.0 / length(a))
}
