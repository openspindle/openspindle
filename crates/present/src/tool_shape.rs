//! A tool as a solid of revolution, built from its dimensions (Autodesk Fusion's tool model: cutting diameter, flute length, shoulder, shaft segments, shank and
//! overall length). The tool library draws it, and the 3D view's tool model can use the same
//! parts. The tool's holder is not part of it.
//!
//! Millimetres. Heights are above the tool's tip, the point a program moves; radii are from the
//! tool's axis.

use openspindle_ports::{Tool, ToolGeometry, ToolKind, ToolShaft};

/// A point of an outline: its radius from the axis and its height above the tip.
pub(crate) type Point = [f64; 2];

/// The flutes cut (a probe's are its ball, which touches); the shaft must not touch the work.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ToolPartRole {
    Flutes,
    Shaft,
}

/// A solid of revolution: its outline, from the axis at its bottom to the axis at its top.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ToolPart {
    pub role: ToolPartRole,
    pub outline: Vec<Point>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ToolShape {
    /// From the tip up: the flutes, then the shaft.
    pub parts: Vec<ToolPart>,
    /// Height of the top above the tip.
    pub length: f64,
    /// The widest radius of any part.
    pub radius: f64,
    /// Where the shank starts: above the cutting end, its shoulder and the shaft's segments.
    pub shank_start: f64,
    /// The shank's radius.
    pub shank: f64,
    /// The record gives no length for the tool, so its shank is drawn at a nominal length.
    pub nominal_length: bool,
}

/// Outline points per quarter circle of a rounded corner.
const QUARTER_STEPS: usize = 12;
/// Without a known length, the shank reaches this many of its diameters above the tip, and at
/// least this many above the neck and the shaft's segments.
const NOMINAL_ABOVE_TIP: f64 = 10.0;
const NOMINAL_ABOVE_NECK: f64 = 4.0;
/// A thread mill is drawn with at most this many teeth, a shaft with at most this many segments.
const MAX_TEETH: i64 = 100;
const MAX_SHAFT_SEGMENTS: usize = 100;
/// Points this close are one point.
const SAME_POINT: f64 = 1e-9;

/// The cutting end's outline from the tip's centre up to the top of its side.
struct Cutter {
    outline: Vec<Point>,
    top: f64,
}

struct Dimensions<'a> {
    radius: f64,
    shank: f64,
    flutes: Option<f64>,
    geometry: &'a ToolGeometry,
}

/// A positive, finite length, else None.
fn positive(value: Option<f64>) -> Option<f64> {
    value.filter(|v| v.is_finite() && *v > 0.0)
}

/// An angle strictly between 0° and `limit`°, in radians.
fn angle(degrees: Option<f64>, limit: f64) -> Option<f64> {
    positive(degrees).filter(|v| *v < limit).map(f64::to_radians)
}

fn arc(center: Point, radius: f64, from: f64, to: f64) -> Vec<Point> {
    let quarter = std::f64::consts::FRAC_PI_2;
    let steps = (((to - from).abs() / quarter) * QUARTER_STEPS as f64).ceil().max(1.0) as usize;
    (0..=steps)
        .map(|index| {
            let theta = from + (to - from) * index as f64 / steps as f64;
            [center[0] + radius * theta.cos(), center[1] + radius * theta.sin()]
        })
        .collect()
}

fn rounded_end(tip: f64, corner: f64, taper: f64, top: f64) -> Cutter {
    let rounding = corner.clamp(0.0, tip);
    let flat = tip - rounding;
    let mut outline = vec![[0.0, 0.0], [flat, 0.0]];
    if rounding > 0.0 {
        outline.extend(arc([flat, rounding], rounding, -std::f64::consts::FRAC_PI_2, -taper));
    }
    let [radius, height] = outline.last().copied().unwrap_or([flat, 0.0]);
    let end = top.max(height);
    outline.push([radius + (end - height) * taper.tan(), end]);
    Cutter { outline, top: end }
}

fn pointed(radius: f64, included: f64, top: f64) -> Cutter {
    let height = radius / (included / 2.0).tan();
    let end = top.max(height);
    Cutter { outline: vec![[0.0, 0.0], [radius, height], [radius, end]], top: end }
}

fn cone(tip: f64, widest: f64, taper: f64, top: Option<f64>) -> Cutter {
    let full = widest.max(tip);
    let reach = (full - tip) / taper.tan();
    let end = top.unwrap_or(if reach > 0.0 { reach } else { 2.0 * full });
    let mut outline = vec![[0.0, 0.0], [tip, 0.0]];
    if reach < end {
        outline.push([full, reach]);
        outline.push([full, end]);
    } else {
        outline.push([tip + end * taper.tan(), end]);
    }
    Cutter { outline, top: end }
}

fn concave_radius(tip: f64, corner: f64, tip_length: f64, top: Option<f64>) -> Cutter {
    let half = std::f64::consts::FRAC_PI_2;
    let mut outline = vec![[0.0, 0.0], [tip, 0.0], [tip, tip_length]];
    outline.extend(arc([tip + corner, tip_length], corner, 2.0 * half, half));
    let side = tip_length + corner;
    let end = top.unwrap_or(side).max(side);
    outline.push([tip + corner, end]);
    Cutter { outline, top: end }
}

fn teeth(radius: f64, pitch: f64, included: f64, count: i64, top: Option<f64>) -> Cutter {
    let depth = (pitch / 2.0 / (included / 2.0).tan()).min(radius * 0.8);
    let root = radius - depth;
    let mut outline = vec![[0.0, 0.0], [root, 0.0]];
    for tooth in 0..count {
        let tooth = tooth as f64;
        outline.push([radius, (tooth + 0.5) * pitch]);
        outline.push([root, (tooth + 1.0) * pitch]);
    }
    let length = count as f64 * pitch;
    let end = top.unwrap_or(length).max(length);
    outline.push([root, end]);
    Cutter { outline, top: end }
}

fn sphere(radius: f64, neck: f64) -> Cutter {
    let meet = (neck / radius).clamp(0.0, 0.99).acos();
    Cutter {
        outline: arc([0.0, radius], radius, -std::f64::consts::FRAC_PI_2, meet),
        top: radius + radius * meet.sin(),
    }
}

fn dovetail(radius: f64, taper: f64, top: f64) -> Cutter {
    Cutter {
        outline: vec![[0.0, 0.0], [radius, 0.0], [(radius - top * taper.tan()).max(radius * 0.2), top]],
        top,
    }
}

fn flute_length(d: &Dimensions<'_>) -> f64 {
    d.flutes.unwrap_or(2.0 * d.radius)
}

fn end_mill(d: &Dimensions<'_>) -> Cutter {
    rounded_end(d.radius, positive(d.geometry.corner_radius).unwrap_or(0.0), 0.0, flute_length(d))
}

/// The taper, or half the included angle; None without either.
fn taper_of(geometry: &ToolGeometry) -> Option<f64> {
    angle(geometry.taper_angle, 90.0).or_else(|| angle(geometry.point_angle, 180.0).map(|a| a / 2.0))
}

fn chamfer(d: &Dimensions<'_>) -> Cutter {
    match taper_of(d.geometry) {
        None => end_mill(d),
        Some(taper) => {
            let tip = positive(d.geometry.tip_diameter).unwrap_or(0.0).min(2.0 * d.radius) / 2.0;
            cone(tip, d.radius, taper, d.flutes)
        }
    }
}

fn drill(d: &Dimensions<'_>) -> Cutter {
    match angle(d.geometry.point_angle, 180.0) {
        None => end_mill(d),
        Some(point) => pointed(d.radius, point, flute_length(d)),
    }
}

fn tapered(d: &Dimensions<'_>, ball: bool) -> Cutter {
    let tip = kind_key(d.geometry.tapered_tip.as_deref().unwrap_or(""));
    let fallback = match ball {
        true => d.radius,
        false => 0.0,
    };
    let corner = match tip.as_str() {
        "ball" => d.radius,
        "flat" => 0.0,
        _ => positive(d.geometry.corner_radius).unwrap_or(fallback),
    };
    rounded_end(d.radius, corner, angle(d.geometry.taper_angle, 90.0).unwrap_or(0.0), flute_length(d))
}

fn ball_on_neck(d: &Dimensions<'_>) -> Cutter {
    let neck = positive(d.geometry.shoulder_diameter).map_or(d.shank, |shoulder| shoulder / 2.0);
    sphere(d.radius, neck)
}

/// The cutting end by type (Autodesk Fusion's types and the V-bit "engraving"); any other type is
/// an end mill.
fn cutter(kind: &ToolKind, d: &Dimensions<'_>) -> Cutter {
    let g = d.geometry;
    match kind {
        ToolKind::BallEndMill => rounded_end(d.radius, d.radius, 0.0, flute_length(d)),
        ToolKind::TaperedMill => tapered(d, false),
        ToolKind::TaperedBallEndMill => tapered(d, true),
        ToolKind::Drill | ToolKind::SpotDrill | ToolKind::CenterDrill => drill(d),
        ToolKind::ChamferMill | ToolKind::CounterSink => chamfer(d),
        ToolKind::Engraving => match taper_of(g) {
            None => end_mill(d),
            Some(taper) => {
                let tip = positive(g.tip_diameter).unwrap_or(2.0 * d.radius).min(2.0 * d.radius);
                cone(tip / 2.0, d.radius.max(d.shank), taper, d.flutes)
            }
        },
        ToolKind::RadiusMill => match positive(g.corner_radius) {
            None => end_mill(d),
            Some(corner) => concave_radius(d.radius, corner, positive(g.tip_length).unwrap_or(0.0), d.flutes),
        },
        ToolKind::ThreadMill => {
            let pitch = positive(g.thread_pitch_max).or(positive(g.thread_pitch_min));
            match (pitch, angle(g.thread_profile_angle, 180.0)) {
                (Some(pitch), Some(profile)) => {
                    let count = g.number_of_teeth.unwrap_or(1).clamp(1, MAX_TEETH);
                    teeth(d.radius, pitch, profile, count, d.flutes)
                }
                _ => end_mill(d),
            }
        }
        ToolKind::LollipopMill | ToolKind::Probe => ball_on_neck(d),
        ToolKind::DovetailMill => match angle(g.taper_angle, 90.0) {
            None => end_mill(d),
            Some(taper) => dovetail(d.radius, taper, flute_length(d)),
        },
        _ => end_mill(d),
    }
}

/// A tool type compared loosely, as the domain's `tool_kind_key` does.
pub(crate) fn kind_key(kind: &str) -> String {
    let mut key = String::with_capacity(kind.len());
    let mut gap = false;
    for character in kind.to_lowercase().chars() {
        if character == '-' || character == '_' || character.is_whitespace() {
            if !gap {
                key.push(' ');
            }
            gap = true;
        } else {
            key.push(character);
            gap = false;
        }
    }
    key.trim().to_owned()
}

fn distinct(points: Vec<Point>) -> Vec<Point> {
    let mut out: Vec<Point> = Vec::with_capacity(points.len());
    for point in points {
        let repeat = out.last().is_some_and(|last| {
            (point[0] - last[0]).abs() <= SAME_POINT && (point[1] - last[1]).abs() <= SAME_POINT
        });
        if !repeat {
            out.push(point);
        }
    }
    out
}

/// The shaft's segments with a height and a diameter, one diameter given at both ends.
fn shaft_profile(shaft: &ToolShaft) -> Vec<(f64, f64, f64)> {
    shaft
        .segments
        .iter()
        .take(MAX_SHAFT_SEGMENTS)
        .filter_map(|segment| {
            let height = positive(segment.height)?;
            let lower = positive(segment.lower_diameter).or(positive(segment.upper_diameter))?;
            let upper = positive(segment.upper_diameter).unwrap_or(lower);
            Some((height, lower, upper))
        })
        .collect()
}

/// The shape a tool's dimensions describe, or None without a cutting diameter. Missing
/// dimensions fall back to the ones given (a shank of the cutting diameter, flutes one diameter
/// long, a nominal length) and inconsistent ones are clamped, so an edited draft always draws.
pub(crate) fn tool_shape(tool: &Tool) -> Option<ToolShape> {
    let cutting = positive(tool.diameter)?;
    let geometry = &tool.geometry;
    let shank = positive(geometry.shank_diameter).unwrap_or(cutting) / 2.0;
    let dimensions =
        Dimensions { radius: cutting / 2.0, shank, flutes: positive(geometry.flute_length), geometry };
    let mut cut = cutter(&tool.kind, &dimensions);
    let side_radius = cut.outline.last().map_or(dimensions.radius, |p| p[0]);
    cut.outline.push([0.0, cut.top]);
    let mut parts = vec![ToolPart { role: ToolPartRole::Flutes, outline: distinct(cut.outline) }];
    let shoulder = positive(geometry.shoulder_length);
    let neck_top = shoulder.filter(|s| *s > cut.top).unwrap_or(cut.top);
    let neck_radius = positive(geometry.shoulder_diameter).map_or(side_radius, |d| d / 2.0);
    let mut shaft = vec![[0.0, cut.top]];
    if neck_top > cut.top {
        shaft.push([neck_radius, cut.top]);
        shaft.push([neck_radius, neck_top]);
    }
    let mut profile_top = neck_top;
    for (height, lower, upper) in shaft_profile(&tool.shaft) {
        shaft.push([lower / 2.0, profile_top]);
        shaft.push([upper / 2.0, profile_top + height]);
        profile_top += height;
    }
    let known = positive(geometry.overall_length);
    let nominal = (NOMINAL_ABOVE_TIP * 2.0 * shank).max(profile_top + NOMINAL_ABOVE_NECK * 2.0 * shank);
    let shank_top = known.unwrap_or(nominal).max(profile_top);
    if shank_top > profile_top {
        shaft.push([shank, profile_top]);
        shaft.push([shank, shank_top]);
    }
    if shaft.len() > 1 {
        shaft.push([0.0, shank_top]);
        parts.push(ToolPart { role: ToolPartRole::Shaft, outline: distinct(shaft) });
    }
    let length = parts.last().and_then(|part| part.outline.last()).map_or(0.0, |p| p[1]);
    let radius = parts.iter().flat_map(|part| part.outline.iter().map(|p| p[0])).fold(0.0, f64::max);
    Some(ToolShape {
        parts,
        length,
        radius,
        shank_start: profile_top,
        shank,
        nominal_length: known.is_none(),
    })
}
