//! Mask clearing paths with even scraping. pcb2gcode, given a single pass,
//! goes once round each mask opening, a tool radius inside its edge; its own passes inward are
//! spaced from that edge with the remainder left in the middle, so the middle of a pad is
//! scraped most and its edge, grazed only by the outermost pass, least. Here each opening's
//! rings run from that outermost loop to an innermost one half a stepover from its middle, the
//! same in every opening, evenly spaced between; the outermost goes round `edge_passes` times.
//! The tool never plunges where it cuts: it comes down to the surface, leads in along the ring
//! on a vertical arc, and after going round leads out over the same stretch, so that stretch is
//! cut as deep as the rest.

use openspindle_nc::block::{NcBlock, read_nc_block};

use super::clipper::{PathD, PathsD, PointD, area, inflate_round, union_even_odd};
use openspindle_nc::codes::is_code;
use openspindle_nc::numbers::hypot;
use openspindle_nc::numbers::parse_number;
use openspindle_nc::writer::{NcLine, PCB2GCODE, micrometres, written};

/// Decimal places Clipper keeps, mm: a tenth of a micrometre.
const PRECISION: i32 = 4;
/// How far a rounded corner may stray from its true arc, mm.
const ARC_TOLERANCE: f64 = 0.002;
/// How exactly an opening's depth is found, mm.
const DEPTH_TOLERANCE: f64 = 0.0005;
/// How far above the surface the tool moves between rings of one opening, mm, at most.
const LIFT: f64 = 0.5;
/// How much of a ring the tool leads in over, and out, at most: a short ring's arc is tighter.
const LEAD_SHARE: f64 = 0.25;
/// How far each lead's steps may stray from its arc in Z, mm: they are as few as that allows.
const LEAD_TOLERANCE: f64 = 0.005;
/// How far a fitted line may stray from the points it replaces, mm (`fitted_moves`): a few
/// percent of a mask bit's width, so a ring needs a point every 15–25° rather than every 5°.
const FIT_TOLERANCE: f64 = 0.01;
/// How far a fitted line's Z may stray from the points it replaces, mm.
const Z_TOLERANCE: f64 = 0.001;
/// The surface, Z0, as pcb2gcode writes it.
const SURFACE: &str = "0.00000";

/// What clearing a mask takes of the converter's validated values.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MaskParameters {
    pub mask_diameter: f64,
    /// Percent of the diameter.
    pub mask_stepover: f64,
    pub mask_edge_passes: f64,
    pub mask_passes: f64,
    /// Below Z0: negative.
    pub mask_depth: f64,
    pub mask_lead_radius: f64,
    pub mask_feed: f64,
    pub mask_vertfeed: f64,
    pub zsafe: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Xy {
    x: f64,
    y: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Xyz {
    x: f64,
    y: f64,
    z: f64,
}

/// What the program writes of a coordinate (`micrometres`), as the machine reads it back.
fn rounded(value: f64) -> f64 {
    parse_number(&micrometres(value))
}

fn close(a: Xy, b: Xy) -> bool {
    (a.x - b.x).abs() < 1e-6 && (a.y - b.y).abs() < 1e-6
}

fn distance(a: Xy, b: Xy) -> f64 {
    hypot(&[a.x - b.x, a.y - b.y])
}

fn distance3(a: Xyz, b: Xyz) -> f64 {
    distance(Xy { x: a.x, y: a.y }, Xy { x: b.x, y: b.y })
}

fn path_of(points: &[Xy]) -> PathD {
    points.iter().map(|point| PointD { x: point.x, y: point.y }).collect()
}

fn points_of(path: &PathD) -> Vec<Xy> {
    path.iter().map(|point| Xy { x: point.x, y: point.y }).collect()
}

/// Whether `point` is inside or on `path`, at `PRECISION`.
fn inside(point: Xy, path: &PathD) -> bool {
    super::clipper::inside(PointD { x: point.x, y: point.y }, path, PRECISION)
}

/// Whether a block starts with the move `code` (G0 or G1) in X, as pcb2gcode writes its moves
/// over a cut and along it.
fn moves_in_x(block: &NcBlock, code: f64) -> bool {
    matches!(block.words.as_slice(), [motion, x, ..] if is_code(motion, 'G', code) && x.letter == 'X')
}

/// pcb2gcode's program split around its cuts: the lines before its first rapid over a cut (the
/// setup and tool change, ending at the travel clearance), the closed loops it cuts below Z0 in
/// order, and the lines after its last cut (the retract and program end).
pub struct Loops {
    pub header: Vec<String>,
    loops: Vec<Vec<Xy>>,
    pub footer: Vec<String>,
}

pub fn read_loops(program: &str) -> Option<Loops> {
    let lines: Vec<&str> = program.split('\n').collect();
    let blocks: Vec<NcBlock> = lines.iter().map(|line| read_nc_block(line)).collect();
    let first = blocks.iter().position(|block| moves_in_x(block, 0.0))?;
    let last = blocks.iter().rposition(|block| moves_in_x(block, 1.0))?;
    if last < first {
        return None;
    }
    let mut loops: Vec<Vec<Xy>> = vec![];
    let mut position = Xy { x: 0.0, y: 0.0 };
    let mut z = f64::INFINITY;
    let mut open = false;
    for block in &blocks[first..=last] {
        let value = |letter: char| block.word(letter).map(|word| word.value);
        let (x, y, next_z) = (value('X'), value('Y'), value('Z'));
        if let Some(next_z) = next_z {
            z = next_z;
            open = false;
        }
        if x.is_none() && y.is_none() {
            continue;
        }
        position = Xy { x: x.unwrap_or(position.x), y: y.unwrap_or(position.y) };
        if z >= 0.0 {
            continue;
        }
        let Some(current) = loops.last_mut().filter(|_| open) else {
            loops.push(vec![position]);
            open = true;
            continue;
        };
        current.push(position);
        // A loop ends where it started; a run that goes on is another loop.
        if current.len() > 3 && close(position, current[0]) {
            open = false;
        }
    }
    let loops = loops
        .into_iter()
        .map(|mut points| {
            if points.len() > 1 && points.first().zip(points.last()).is_some_and(|(a, b)| close(*a, *b)) {
                points.pop();
            }
            points
        })
        .filter(|points| points.len() >= 3)
        .collect();
    Some(Loops {
        header: lines[..first].iter().map(|line| (*line).to_owned()).collect(),
        loops,
        footer: lines[last + 1..].iter().map(|line| (*line).to_owned()).collect(),
    })
}

/// An opening its loops bound: its outer path and the holes in it, the index of its first loop,
/// and the direction pcb2gcode went round it (that of `area`).
struct Opening {
    outer: PathD,
    holes: Vec<PathD>,
    first: Option<usize>,
    sign: f64,
}

fn sign_of(value: f64) -> f64 {
    if value > 0.0 {
        1.0
    } else if value < 0.0 {
        -1.0
    } else {
        0.0
    }
}

/// The openings the loops bound, in the order their first loops come.
fn openings_of(loops: &[Vec<Xy>]) -> Vec<Opening> {
    let subjects: PathsD = loops.iter().map(|points| path_of(points)).collect();
    let united = union_even_odd(&subjects, PRECISION);
    let mut openings: Vec<Opening> = united
        .iter()
        .filter(|path| area(path) > 0.0)
        .map(|outer| Opening {
            outer: outer.clone(),
            holes: vec![],
            first: loops.iter().position(|points| points.first().is_some_and(|point| inside(*point, outer))),
            sign: 1.0,
        })
        .collect();
    for hole in united.iter().filter(|path| area(path) < 0.0) {
        let Some(start) = hole.first().map(|point| Xy { x: point.x, y: point.y }) else { continue };
        let owner = openings
            .iter_mut()
            .filter(|opening| inside(start, &opening.outer))
            .min_by(|a, b| area(&a.outer).abs().total_cmp(&area(&b.outer).abs()));
        if let Some(owner) = owner {
            owner.holes.push(hole.clone());
        }
    }
    for opening in &mut openings {
        if let Some(points) = opening.first.and_then(|first| loops.get(first)) {
            let sign = sign_of(area(&path_of(points)));
            opening.sign = if sign == 0.0 { 1.0 } else { sign };
        }
    }
    // `findIndex`'s -1 for no loop sorts first.
    openings.sort_by_key(|opening| opening.first.map_or(-1, |first| first as i64));
    openings
}

fn shrink(paths: &PathsD, delta: f64) -> PathsD {
    if delta == 0.0 {
        return paths.clone();
    }
    inflate_round(paths, -delta, 2.0, PRECISION, ARC_TOLERANCE)
}

/// How far an opening's tool area reaches inward: the largest shrink that leaves any of it.
fn depth_of(paths: &PathsD) -> f64 {
    // Nothing is left once the shrink passes half the opening's width or height.
    let first = paths.first().map(points_of).unwrap_or_default();
    let extent = |values: Vec<f64>| {
        values.iter().copied().fold(f64::NEG_INFINITY, f64::max)
            - values.iter().copied().fold(f64::INFINITY, f64::min)
    };
    let width = extent(first.iter().map(|point| point.x).collect());
    let height = extent(first.iter().map(|point| point.y).collect());
    let mut low = 0.0;
    let mut high = width.min(height) / 2.0 + DEPTH_TOLERANCE;
    while high - low > DEPTH_TOLERANCE {
        let middle = (low + high) / 2.0;
        if shrink(paths, middle).is_empty() {
            high = middle;
        } else {
            low = middle;
        }
    }
    low
}

/// An opening's rings, outermost first, each its paths and how many times the tool goes round
/// them: the outermost loop `edge_passes` times, then once each the paths at offsets evenly
/// spaced at most `step` apart, down to the innermost half a `step` from the opening's middle.
/// An opening too narrow for more keeps its outermost loop alone.
fn rings_of(paths: &PathsD, step: f64, edge_passes: f64) -> Vec<(PathsD, f64)> {
    let inward = depth_of(paths) - step / 2.0;
    let count = if inward > DEPTH_TOLERANCE { (inward / step).ceil() as usize } else { 0 };
    let mut rings = vec![(paths.clone(), edge_passes)];
    for ring in 1..=count {
        let shrunk = shrink(paths, (ring as f64 * inward) / count as f64);
        if !shrunk.is_empty() {
            rings.push((shrunk, 1.0));
        }
    }
    rings
}

/// A closed path in direction `sign`, starting at its point nearest `near`.
fn from(path: &PathD, sign: f64, near: Xy) -> Vec<Xy> {
    let mut directed = points_of(path);
    if sign_of(area(path)) != sign {
        directed.reverse();
    }
    let mut start = 0;
    for (index, point) in directed.iter().enumerate() {
        if distance(*point, near) < distance(directed[start], near) {
            start = index;
        }
    }
    let mut rotated = directed[start..].to_vec();
    rotated.extend_from_slice(&directed[..start]);
    rotated
}

/// The moves round a closed path from its first point, `laps` times, at `depth` below Z0, from
/// and back to Z0, leading in and out along the path itself on vertical arcs of `radius`.
fn led_laps(points: &[Xy], laps: f64, depth: f64, radius: f64) -> Vec<Xyz> {
    let mut ring = points.to_vec();
    ring.push(points[0]);
    let mut along = vec![0.0];
    for index in 1..ring.len() {
        along.push(along[index - 1] + distance(ring[index - 1], ring[index]));
    }
    let length = along.last().copied().unwrap_or(0.0);
    let deep = -depth;
    let wanted = radius.max(deep);
    // The horizontal stretch an arc of radius r takes to come down `deep`, and back.
    let lead = (2.0 * wanted * deep - deep * deep).sqrt().min(length * LEAD_SHARE);
    let arc = (lead * lead + deep * deep) / (2.0 * deep);
    let out = laps * length;
    let end = out + lead;
    // How far below full depth an arc tangent to it at `u` = 0 is at distance `u` along.
    let rise = |u: f64| arc - (arc * arc - u * u).max(0.0).sqrt();
    let z_at = |s: f64| {
        if s < lead {
            -(deep - rise(lead - s))
        } else if s <= out {
            depth
        } else {
            -rise(end - s)
        }
    };
    let point_at = |s: f64| {
        let at = s - (s / length).floor() * length;
        // The first corner at or past `at`.
        let (mut low, mut high) = (1, along.len() - 1);
        while low < high {
            let middle = (low + high) >> 1;
            if along[middle] < at {
                low = middle + 1;
            } else {
                high = middle;
            }
        }
        let span = along[low] - along[low - 1];
        let t = if span != 0.0 { (at - along[low - 1]) / span } else { 0.0 };
        let (a, b) = (ring[low - 1], ring[low]);
        Xy { x: a.x + (b.x - a.x) * t, y: a.y + (b.y - a.y) * t }
    };
    // Every corner the moves pass, and the leads' arcs in steps that stay within
    // `LEAD_TOLERANCE` of them: a chord of a circle strays r(1 − cos(θ/2)) from it.
    let sweep = (lead / arc).min(1.0).asin();
    let steps = ((sweep / (2.0 * (1.0 - LEAD_TOLERANCE / arc).max(-1.0).acos())).ceil()).max(1.0) as usize;
    let mut stops = vec![lead, out, end];
    for step in 1..steps {
        stops.push((lead * step as f64) / steps as f64);
        stops.push(out + (lead * step as f64) / steps as f64);
    }
    let mut lap = 0.0;
    while lap <= laps {
        for s in &along[1..] {
            if lap * length + s < end {
                stops.push(lap * length + s);
            }
        }
        lap += 1.0;
    }
    stops.sort_by(f64::total_cmp);
    stops.dedup_by(|a, b| a == b);
    stops
        .into_iter()
        .map(|s| {
            let point = point_at(s);
            Xyz { x: point.x, y: point.y, z: z_at(s) }
        })
        .collect()
}

/// Whether Z goes from `points[a]` to `points[b]` in proportion to `along`, the distance travelled.
fn linear_z(points: &[Xyz], a: usize, b: usize, along: &[f64]) -> bool {
    let total = along[b - a];
    ((a + 1)..b).all(|index| {
        let expected = points[a].z + ((points[b].z - points[a].z) * along[index - a]) / total;
        (points[index].z - expected).abs() <= Z_TOLERANCE
    })
}

/// Whether `points[a]` to `points[b]` lie on the straight line between them, in order.
fn fits_line(points: &[Xyz], a: usize, b: usize) -> bool {
    let (p, q) = (points[a], points[b]);
    let length = distance3(p, q);
    if length < 1e-9 {
        return false;
    }
    let mut along = vec![0.0];
    for point in &points[a + 1..=b] {
        let t = ((point.x - p.x) * (q.x - p.x) + (point.y - p.y) * (q.y - p.y)) / length;
        let off = (((point.y - p.y) * (q.x - p.x) - (point.x - p.x) * (q.y - p.y)) / length).abs();
        if off > FIT_TOLERANCE || t < along.last().copied().unwrap_or(0.0) - FIT_TOLERANCE {
            return false;
        }
        along.push(t);
    }
    linear_z(points, a, b, &along)
}

/// The G-code for moves through `points` from the first, where the tool is: runs of points one
/// straight line passes within `FIT_TOLERANCE` of become that line, each at `feed_for` its own
/// start and end. Only absolute straight moves (G01), never arcs: the Z1 can lose or repeat a
/// line of a played file without saying so, which costs a straight move a chord at most, but
/// moves an arc's centre (I, J from wherever the tool is) and turns it into a stray full circle.
fn fitted_moves(points: &[Xyz], feed_for: impl Fn(Xyz, Xyz) -> f64) -> Vec<NcLine> {
    let mut lines = vec![];
    let mut rate: Option<f64> = None;
    let mut a = 0;
    while a + 1 < points.len() {
        let mut end = a + 1;
        while end + 1 < points.len() && fits_line(points, a, end + 1) {
            end += 1;
        }
        let feed = feed_for(points[a], points[end]);
        if rate != Some(feed) {
            lines.push(NcLine::linear().feed(feed));
        }
        rate = Some(feed);
        // Every line whole, G01 X Y Z: a line the machine loses or plays twice then costs that
        // move alone, where a Z left out would keep a stray line's height for the rest of the ring.
        let p = points[end];
        lines.push(NcLine::linear().axis('X', p.x).axis('Y', p.y).axis('Z', p.z));
        a = end;
    }
    lines
}

/// pcb2gcode's single-pass mask program with each opening cleared by even rings (`rings_of`),
/// each led in and out (`led_laps`) and gone round `mask_passes` times as often as `rings_of`
/// says: its setup and end stay as they are. Each opening is one run of moves, so it stays one
/// part of the toolpath; between its rings the tool lifts `LIFT` (at most the travel clearance)
/// and comes down to the surface at the next one's start, where the last ring's lead-out ended.
pub fn mask_program(program: &str, parameters: &MaskParameters) -> String {
    let Some(read) = read_loops(program) else { return program.to_owned() };
    let Some(mut at) = read.loops.first().and_then(|points| points.first()).copied() else {
        return program.to_owned();
    };
    let step = (parameters.mask_diameter * parameters.mask_stepover) / 100.0;
    let lift = LIFT.min(parameters.zsafe);
    let plunge = NcLine::linear().feed(parameters.mask_vertfeed);
    let mut body: Vec<NcLine> = vec![];
    for opening in openings_of(&read.loops) {
        let mut first = true;
        let mut paths_of_opening: PathsD = vec![opening.outer.clone()];
        paths_of_opening.extend(opening.holes.iter().cloned());
        for (ring, laps) in rings_of(&paths_of_opening, step, parameters.mask_edge_passes) {
            let mut paths: Vec<PathD> = ring;
            while !paths.is_empty() {
                // Nearest first; holes go round opposite their opening, as pcb2gcode cuts them.
                let nearest = |path: &PathD| {
                    points_of(path).iter().map(|point| distance(*point, at)).fold(f64::INFINITY, f64::min)
                };
                paths.sort_by(|a, b| nearest(a).total_cmp(&nearest(b)));
                let path = paths.remove(0);
                let sign = if area(&path) > 0.0 { opening.sign } else { -opening.sign };
                let points = from(&path, sign, at);
                let Some(start) = points.first().copied() else { continue };
                if first {
                    body.push(
                        NcLine::rapid().axis('X', start.x).axis('Y', start.y).note("rapid move to begin."),
                    );
                    body.push(plunge.clone());
                    body.push(NcLine::linear().axis_written('Z', SURFACE));
                } else {
                    body.push(NcLine::linear().axis('Z', lift).note("lift to the next ring"));
                    body.push(NcLine::linear().axis('X', start.x).axis('Y', start.y).axis('Z', lift));
                    body.push(plunge.clone());
                    body.push(NcLine::linear().axis_written('Z', SURFACE).note("down to the surface"));
                }
                body.push(NcLine::comment("lead in along the ring"));
                // Each pass goes round every ring again, within the same lead-in and lead-out.
                let moves = led_laps(
                    &points,
                    laps * parameters.mask_passes,
                    parameters.mask_depth,
                    parameters.mask_lead_radius,
                );
                // As written: the feeds are held to the coordinates the machine gets.
                let path3: Vec<Xyz> = std::iter::once(Xyz { x: start.x, y: start.y, z: 0.0 })
                    .chain(moves.iter().copied())
                    .map(|point| Xyz { x: rounded(point.x), y: rounded(point.y), z: rounded(point.z) })
                    .collect();
                // A move's feed: going down no faster than the plunge feed (the feed times the
                // share that is vertical), rounded down to a tenth.
                let feed_for = |from3: Xyz, to3: Xyz| {
                    let down = from3.z - to3.z;
                    if down <= 0.0 {
                        return parameters.mask_feed;
                    }
                    let length = hypot(&[to3.x - from3.x, to3.y - from3.y, down]);
                    parameters
                        .mask_feed
                        .min(((parameters.mask_vertfeed * length) / down * 10.0).floor() / 10.0)
                };
                body.extend(fitted_moves(&path3, feed_for));
                if let Some(last) = moves.last() {
                    at = Xy { x: last.x, y: last.y };
                }
                first = false;
            }
        }
        body.push(NcLine::rapid().axis('Z', parameters.zsafe).note("retract"));
        body.push(NcLine::blank());
    }
    let mut lines = read.header;
    lines.extend(written(&body, &PCB2GCODE));
    lines.extend(read.footer);
    lines.join("\n")
}
