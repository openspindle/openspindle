//! What an inspection measured, from the contacts it reported: a line fitted to a straightness
//! inspection's points (its angle and straightness), a rectangle's size, centre and squareness, and
//! whether they pass within the tolerance, where one is set. Nothing pauses for a result.

use serde::{Deserialize, Serialize};

use crate::primitives::Point3;
use crate::probing::strategy::TouchMotion;

use super::params::{InspectionParams, InspectionStrategy};
use super::plan::{InspectionRun, inspection_run};

/// A side touch's contact, the ball's centre in X and Y, and the way the probe moved to it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SideContact {
    pub at: [f64; 2],
    pub direction: [f64; 2],
}

/// Which of the contacts a method's run reported are its side touches, in the order its touches
/// run (`InspectionMethod::contacts`); None where it reported fewer than it makes.
pub type ContactsReader = fn(&InspectionParams, &[Point3]) -> Option<Vec<SideContact>>;

/// The contacts of a played file whose every G38.2 reports one, in order: a fast and a slow
/// contact for each touch, the top's first where it touches one, the slow one counting. The
/// directions are the run's own; a straightness inspection's along X, as the fit does not read it
/// (its offset is the same for every point).
pub fn played_contacts(params: &InspectionParams, contacts: &[Point3]) -> Option<Vec<SideContact>> {
    let motion = TouchMotion { fast_feed: 0.0, slow_feed: 0.0, back_off: 0.0, approach_feed: None };
    let run = inspection_run(params, Some([1.0, 0.0]), &motion)?;
    let skip = if run.top.is_some() { 2 } else { 0 };
    if contacts.len() < skip + 2 * run.sides.len() {
        return None;
    }
    run.sides
        .iter()
        .enumerate()
        .map(|(index, touch)| {
            contacts.get(skip + 2 * index + 1).map(|contact| SideContact {
                at: [contact[0], contact[1]],
                direction: [touch.direction[0], touch.direction[1]],
            })
        })
        .collect()
}

/// The side contacts of a run sent touch by touch (`interactive_inspection`): the slow touch's
/// contact of each of its side touches, in order, with the way that touch moved. None unless
/// there is one for every side touch.
pub fn streamed_contacts(run: &InspectionRun, contacts: &[Point3]) -> Option<Vec<SideContact>> {
    if contacts.len() != run.sides.len() {
        return None;
    }
    let sides = run.sides.iter().zip(contacts).map(|(touch, contact)| SideContact {
        at: [contact[0], contact[1]],
        direction: [touch.direction[0], touch.direction[1]],
    });
    Some(sides.collect())
}

/// Where each contact's ball met the surface: half the ball further on the way it moved.
pub fn compensated(contacts: &[SideContact], ball: f64) -> Vec<SideContact> {
    let radius = ball / 2.0;
    contacts
        .iter()
        .map(|contact| SideContact {
            at: [
                contact.at[0] + contact.direction[0] * radius,
                contact.at[1] + contact.direction[1] * radius,
            ],
            direction: contact.direction,
        })
        .collect()
}

/// A line fitted to points by least squares (perpendicular to it).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LineFit {
    /// Its angle to the machine axis it runs nearest to, degrees, counter-clockwise positive.
    pub angle: f64,
    /// The spread of the points either side of it, peak to valley, mm.
    pub straightness: f64,
    /// The points' root mean square distance from it, mm.
    pub rms: f64,
    pub points: usize,
}

/// The line through points that fits them best by least squares, its angle to the nearest
/// axis and the spread of the residuals; None for fewer than 2 points, or all in one place.
pub fn fit_line(points: &[[f64; 2]]) -> Option<LineFit> {
    if points.len() < 2 {
        return None;
    }
    let count = points.len() as f64;
    let cx = points.iter().map(|point| point[0]).sum::<f64>() / count;
    let cy = points.iter().map(|point| point[1]).sum::<f64>() / count;
    let (mut sxx, mut syy, mut sxy) = (0.0, 0.0, 0.0);
    for [x, y] in points {
        let (dx, dy) = (x - cx, y - cy);
        sxx += dx * dx;
        syy += dy * dy;
        sxy += dx * dy;
    }
    if sxx + syy <= f64::EPSILON {
        return None;
    }
    // The principal direction of the points' spread.
    let theta = 0.5 * (2.0 * sxy).atan2(sxx - syy);
    let (sin, cos) = theta.sin_cos();
    let residuals: Vec<f64> = points.iter().map(|[x, y]| -sin * (x - cx) + cos * (y - cy)).collect();
    let high = residuals.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let low = residuals.iter().copied().fold(f64::INFINITY, f64::min);
    let rms = (residuals.iter().map(|value| value * value).sum::<f64>() / count).sqrt();
    Some(LineFit {
        angle: to_nearest_axis(theta.to_degrees()),
        straightness: high - low,
        rms,
        points: points.len(),
    })
}

/// An angle in degrees as its turn from the nearest axis, within ±45°.
fn to_nearest_axis(angle: f64) -> f64 {
    let folded = angle.rem_euclid(90.0);
    if folded > 45.0 { folded - 90.0 } else { folded }
}

/// A rectangle measured on its four sides.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RectangleFit {
    /// Between its sides in X and in Y, mm.
    pub size: [f64; 2],
    /// Midway between them, in the contacts' coordinates (the machine's).
    pub centre: [f64; 2],
    /// How far its corner angle is from 90°, degrees: the Y sides' angle less the X sides'. None
    /// without two points on every side.
    pub squareness: Option<f64>,
}

/// The mean of values; None for none.
fn mean(values: impl Iterator<Item = f64>) -> Option<f64> {
    let (sum, count) = values.fold((0.0, 0usize), |(sum, count), value| (sum + value, count + 1));
    if count > 0 { Some(sum / count as f64) } else { None }
}

/// The contacts of one side, by the axis and sign of the way they touched.
fn side(contacts: &[SideContact], axis: usize, sign: f64) -> Vec<[f64; 2]> {
    contacts.iter().filter(|contact| contact.direction[axis] * sign > 0.5).map(|contact| contact.at).collect()
}

/// The angle of a side's line through its two ends, from the axis it runs along, degrees.
fn side_angle(points: &[[f64; 2]], along: usize) -> Option<f64> {
    if points.len() < 2 {
        return None;
    }
    let mut sorted = points.to_vec();
    sorted.sort_by(|a, b| a[along].total_cmp(&b[along]));
    let (first, last) = (sorted.first()?, sorted.last()?);
    let (dx, dy) = (last[0] - first[0], last[1] - first[1]);
    let angle = match along {
        0 => dy.atan2(dx),
        _ => (-dx).atan2(dy),
    };
    Some(angle.to_degrees())
}

/// A rectangle from its surface contacts (`compensated`): in each axis the two sides touched
/// either way, their distance its size and their middle its centre; with two points on every
/// side, its squareness. None without a side touched each way in both axes.
pub fn fit_rectangle(contacts: &[SideContact]) -> Option<RectangleFit> {
    let mut size = [0.0; 2];
    let mut centre = [0.0; 2];
    let mut lines: [Vec<[f64; 2]>; 4] = Default::default();
    for axis in 0..2 {
        let plus = side(contacts, axis, 1.0);
        let minus = side(contacts, axis, -1.0);
        let a = mean(plus.iter().map(|point| point[axis]))?;
        let b = mean(minus.iter().map(|point| point[axis]))?;
        size[axis] = (a - b).abs();
        centre[axis] = (a + b) / 2.0;
        lines[2 * axis] = plus;
        lines[2 * axis + 1] = minus;
    }
    // X sides run along Y, Y sides along X.
    let x_sides = [side_angle(&lines[0], 1), side_angle(&lines[1], 1)];
    let y_sides = [side_angle(&lines[2], 0), side_angle(&lines[3], 0)];
    let squareness = match (x_sides, y_sides) {
        ([Some(a), Some(b)], [Some(c), Some(d)]) => Some((a + b) / 2.0 - (c + d) / 2.0),
        _ => None,
    };
    Some(RectangleFit { size, centre, squareness })
}

/// What an inspection measured.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum InspectionResult {
    Line(LineFit),
    Rectangle(RectangleFit),
}

/// An inspection's result, its nominal size for a rectangle, and whether it passes within the
/// tolerance where one is set: a line by its straightness, a rectangle by both sizes' deviation
/// from nominal.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InspectionReport {
    pub result: InspectionResult,
    pub nominal: Option<[f64; 2]>,
    pub tolerance: Option<f64>,
    pub pass: Option<bool>,
}

/// Within a tolerance, give or take rounding.
fn within(value: f64, tolerance: f64) -> bool {
    value.abs() <= tolerance + 1e-9
}

/// What an inspection measured from its side contacts (`ContactsReader`) with a ball of `ball`
/// mm: None where they fit no line or rectangle.
pub fn inspection_report(
    params: &InspectionParams,
    contacts: &[SideContact],
    ball: f64,
) -> Option<InspectionReport> {
    let surface = compensated(contacts, ball);
    let tolerance = params.tolerance;
    match params.strategy {
        InspectionStrategy::Straightness => {
            let points: Vec<[f64; 2]> = surface.iter().map(|contact| contact.at).collect();
            let line = fit_line(&points)?;
            Some(InspectionReport {
                result: InspectionResult::Line(line),
                nominal: None,
                tolerance,
                pass: tolerance.map(|tolerance| within(line.straightness, tolerance)),
            })
        }
        InspectionStrategy::RectangularFeature => {
            let rectangle = fit_rectangle(&surface)?;
            let nominal = params.size;
            Some(InspectionReport {
                result: InspectionResult::Rectangle(rectangle),
                nominal: Some(nominal),
                tolerance,
                pass: tolerance.map(|tolerance| {
                    (0..2).all(|axis| within(rectangle.size[axis] - nominal[axis], tolerance))
                }),
            })
        }
    }
}
