//! The toolpath layer: each setup's ready toolpath, placed at its work origin and lifted over
//! its stock, the active setup's stronger than the others.
//!
//! Its moves are told apart as CAM programs colour them, from their shape alone (the program's
//! feeds are not in the moves): within each operation, a feed down into the material that
//! starts steeply (a plunge, then the ramp or lead-in arc it runs into) is a plunge, its mirror
//! a retract, and level feeds between a retract and the next plunge a link. The rest of the
//! feeds cut. A probing operation (one with a probing, touch-off or scan section) probes with all
//! its feeds; the touches a tool change makes on the tool setter stay probing
//! in any operation. A probing operation gets a cone where each search touches, pointing along
//! it; each other operation a cone at the top of the descent into its first feed and at the top
//! of the ascent after its last. A rapid back along a probe's line, which
//! would draw over the touch, probes too.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use glam::Vec3;
use openspindle_ports::{
    BoundingBox, DrawnMoves, ItemRef, MoveKind, Outline, SectionKind, SetupId, SetupOutline, ToolpathData,
};
use openspindle_scene::{self as scene, PathRange};

use super::convert::{Normalised, arc_id, f64_point};
use super::picks::{ScenePick, ScenePicks};
use super::visibility::strength;
use super::{SceneInput, SceneMemo, SceneSources, SetupLayout, ShownToolpath, paths_hidden};

/// How strongly the toolpath is drawn, and a selected part of it (a section chosen in the tree,
/// a toolpath picked in the view). Selection shows only by opacity, at the same width: while
/// some of its moves are selected, the rest is dimmed under them.
pub(super) const ACTIVE_PATH_OPACITY: f32 = 1.0;
const SELECTED_PATH_OPACITY: f32 = 1.0;
const SELECTION_DIM_OPACITY: f32 = 0.35;

/// Moves' start and end points, in work coordinates.
pub(super) type Ends = (Arc<[[f32; 3]]>, Arc<[[f32; 3]]>);

/// A setup's ready toolpath and what is derived from it once.
pub(super) struct PathCache {
    pub(super) data: Arc<ToolpathData>,
    pub(super) kind: Arc<[scene::MoveKind]>,
    /// The operations' entry and exit cones, in work coordinates.
    pub(super) cones: Arc<[scene::Cone]>,
    /// The operation (its index in `data.operations`) each of `cones` is of.
    pub(super) cone_operations: Arc<[Option<u16>]>,
    /// The moves' ends with the travel outside the operations' entry and exit cones (to and
    /// from a tool change or park, before, between and after them) drawn as nothing, where
    /// there is such travel: how the Prepare view draws them.
    pub(super) trimmed: Option<Ends>,
    /// Every move's ends, in work coordinates.
    pub(super) all: Option<BoundingBox>,
    /// The cutting moves' ends (feeds and arcs), in work coordinates.
    pub(super) cuts: Option<BoundingBox>,
}

impl PathCache {
    /// The cache of `data`'s toolpath, drawn as its drawn moves (`ToolpathData::drawn`): every
    /// index it keeps is a drawn move's.
    pub(super) fn new(data: &Arc<ToolpathData>) -> Self {
        let drawn = &data.drawn;
        let mut kinds: Vec<scene::MoveKind> = drawn.kind.iter().map(|&k| scene_kind(k)).collect();
        let mut cones = Vec::new();
        let mut cone_operations = Vec::new();
        // The moves each operation draws in the Prepare view: from its entry cone to its exit
        // cone; a probing operation's touches, each group of them without the travel down to, up
        // from and between them, a cone where each touches.
        let mut spans: Vec<(usize, usize)> = Vec::new();
        for (operation, range) in operation_ranges(drawn) {
            if operation.is_some_and(|index| probes(data, index)) {
                as_probing(&mut kinds[range.clone()]);
                touch_cones(&drawn.from, &drawn.to, &drawn.kind, range.clone(), &mut cones);
                spans.extend(touch_groups(&drawn.from, &drawn.to, &kinds, range));
            } else if let Some(span) = classify(&drawn.from, &drawn.to, range, &mut kinds, &mut cones) {
                spans.push(span);
            }
            cone_operations.resize(cones.len(), operation);
        }
        let trimmed = trimmed(drawn, &spans);
        retraced_probes(drawn, &mut kinds);
        let kind: Arc<[scene::MoveKind]> = kinds.into();
        let mut all: Option<BoundingBox> = None;
        let mut cuts: Option<BoundingBox> = None;
        for i in 0..drawn.len() {
            let (Some(from), Some(to), Some(&k)) = (drawn.from.get(i), drawn.to.get(i), drawn.kind.get(i))
            else {
                break;
            };
            let ends = BoundingBox::new(f64_point(*from), f64_point(*to)).normalised();
            all = Some(all.map_or(ends, |b| b.union(&ends)));
            if matches!(k, MoveKind::Feed | MoveKind::Arc) {
                cuts = Some(cuts.map_or(ends, |b| b.union(&ends)));
            }
        }
        Self {
            data: Arc::clone(data),
            kind,
            cones: cones.into(),
            cone_operations: cone_operations.into(),
            trimmed,
            all,
            cuts,
        }
    }
}

/// `data`'s move ends with every move outside `spans` (the travel to the first operation, between
/// operations and after the last: to and from a tool change or park) drawn as nothing, where the
/// drawn moves last ended (or first begin), so indices still address the same moves; None when
/// every move is in a span, or none is.
fn trimmed(data: &DrawnMoves, spans: &[(usize, usize)]) -> Option<Ends> {
    let n = data.from.len().min(data.to.len());
    let inside = |i: usize| spans.iter().any(|&(first, last)| (first..=last).contains(&i));
    let first = (0..n).find(|&i| inside(i))?;
    if (0..n).all(inside) {
        return None;
    }
    let mut from = data.from.to_vec();
    let mut to = data.to.to_vec();
    let mut at = data.from[first];
    for i in 0..n {
        if inside(i) {
            at = data.to[i];
        } else {
            from[i] = at;
            to[i] = at;
        }
    }
    Some((from.into(), to.into()))
}

/// The cache's cones but the setup's hidden operations'; the cache's own while none is hidden.
fn shown_cones(plate: &SetupOutline, cache: &PathCache, sources: &dyn SceneSources) -> Arc<[scene::Cone]> {
    let hidden = |operation: &Option<u16>| {
        operation.and_then(|index| cache.data.operations.get(usize::from(index))).is_some_and(|span| {
            sources.hidden(&ItemRef::Operation { setup: plate.id.clone(), operation: span.id.clone() })
        })
    };
    if sources.hides_nothing() || !cache.cone_operations.iter().any(hidden) {
        return Arc::clone(&cache.cones);
    }
    cache
        .cones
        .iter()
        .zip(cache.cone_operations.iter())
        .filter(|(_, operation)| !hidden(operation))
        .map(|(cone, _)| *cone)
        .collect()
}

/// `ends` with the moves of the setup's hidden operations drawn as nothing (where the drawn moves
/// last ended), so indices still address the same moves; `ends` itself while none is hidden.
fn without_hidden(plate: &SetupOutline, data: &ToolpathData, sources: &dyn SceneSources, ends: Ends) -> Ends {
    if sources.hides_nothing() {
        return ends;
    }
    let hidden = |index: u16| {
        data.operations.get(usize::from(index)).is_some_and(|span| {
            sources.hidden(&ItemRef::Operation { setup: plate.id.clone(), operation: span.id.clone() })
        })
    };
    let ranges: Vec<Range<usize>> = operation_ranges(&data.drawn)
        .into_iter()
        .filter_map(|(operation, range)| operation.filter(|index| hidden(*index)).map(|_| range))
        .collect();
    if ranges.is_empty() {
        return ends;
    }
    let (mut from, mut to) = (ends.0.to_vec(), ends.1.to_vec());
    let n = from.len().min(to.len());
    let mut at = from.first().copied().unwrap_or_default();
    let mut ranges = ranges.iter().peekable();
    for i in 0..n {
        while ranges.peek().is_some_and(|range| range.end <= i) {
            ranges.next();
        }
        if ranges.peek().is_some_and(|range| range.contains(&i)) {
            from[i] = at;
            to[i] = at;
        } else {
            at = to[i];
        }
    }
    (from.into(), to.into())
}

/// Keeps one cache entry per setup with a ready toolpath, rebuilt only when its data is new.
pub(super) fn refresh_paths(input: &SceneInput<'_>, memo: &mut SceneMemo) {
    let outline = input.outline;
    memo.paths.retain(|id, cache| {
        input.sources.toolpath(id).is_some_and(|data| Arc::ptr_eq(data, &cache.data))
            && outline.setup(id).is_some()
    });
    memo.path_ids_scratch.clear();
    for plate in &outline.setups {
        let Some(data) = input.sources.toolpath(&plate.id) else {
            memo.path_ids_scratch.push(0);
            continue;
        };
        if !memo.paths.contains_key(&plate.id) {
            memo.paths.insert(plate.id.clone(), PathCache::new(data));
        }
        memo.path_ids_scratch.push(arc_id(data));
    }
    std::mem::swap(&mut memo.path_ids, &mut memo.path_ids_scratch);
}

/// The one toolpath `toolpath` names, as the scene draws it: a setup's whole program but its
/// hidden operations, or one operation's moves alone; with the index in its setup's moves of
/// the first move it draws; with `trim`, without the travel outside the operations' entry and
/// exit cones (the Prepare view). Nothing of the other setups or operations is in the scene.
pub(super) fn build_toolpaths(
    outline: &Outline,
    layout: &[SetupLayout],
    paths: &HashMap<SetupId, PathCache>,
    sources: &dyn SceneSources,
    toolpath: &ShownToolpath,
    trim: bool,
    picks: &ScenePicks,
) -> (Vec<scene::Toolpath>, Vec<(SetupId, usize)>) {
    let shown = strength(sources.visibility().toolpaths);
    let Some(id) = toolpath.setup() else { return (Vec::new(), Vec::new()) };
    let Some((plate, placed)) = outline.setups.iter().zip(layout).find(|(plate, _)| plate.id == *id) else {
        return (Vec::new(), Vec::new());
    };
    let Some(cache) = paths.get(&plate.id) else { return (Vec::new(), Vec::new()) };
    if paths_hidden(plate, sources) {
        return (Vec::new(), Vec::new());
    }
    let (from, to) = match (&cache.trimmed, trim) {
        (Some((from, to)), true) => (Arc::clone(from), Arc::clone(to)),
        _ => (Arc::clone(&cache.data.drawn.from), Arc::clone(&cache.data.drawn.to)),
    };
    let (range, from, to, kind, cones) = match toolpath {
        ShownToolpath::Operation(_, operation) => {
            let Some(index) = cache.data.operations.iter().position(|span| span.id == *operation) else {
                return (Vec::new(), Vec::new());
            };
            let index = u16::try_from(index).unwrap_or(u16::MAX);
            let Some(range) = operation_ranges(&cache.data.drawn)
                .into_iter()
                .filter(|(of, _)| *of == Some(index))
                .map(|(_, range)| range)
                .reduce(|a, b| a.start.min(b.start)..a.end.max(b.end))
            else {
                return (Vec::new(), Vec::new());
            };
            let slice = |ends: &Arc<[[f32; 3]]>| -> Arc<[[f32; 3]]> {
                ends.get(range.clone()).unwrap_or_default().into()
            };
            let kind: Arc<[scene::MoveKind]> = cache.kind.get(range.clone()).unwrap_or_default().into();
            let cones: Arc<[scene::Cone]> = cache
                .cones
                .iter()
                .zip(cache.cone_operations.iter())
                .filter(|(_, of)| **of == Some(index))
                .map(|(cone, _)| *cone)
                .collect();
            (range.clone(), slice(&from), slice(&to), kind, cones)
        }
        _ => {
            let (from, to) = without_hidden(plate, &cache.data, sources, (from, to));
            (0..from.len(), from, to, Arc::clone(&cache.kind), shown_cones(plate, cache, sources))
        }
    };
    let out = vec![scene::Toolpath {
        placement: placed.lifted(),
        from,
        to,
        kind,
        opacity: shown * ACTIVE_PATH_OPACITY,
        selected_opacity: shown * SELECTED_PATH_OPACITY,
        pick: picks.id(&ScenePick::Toolpath { setup: plate.id.clone() }),
        cones,
    }];
    (out, vec![(plate.id.clone(), range.start)])
}

/// `toolpaths` with each one that has selected moves in `ranges` dimmed, sharing its moves (the
/// viewer keeps their buffers); `toolpaths` itself while none has.
pub(super) fn dimmed(
    toolpaths: &Arc<Vec<scene::Toolpath>>,
    ranges: &[PathRange],
) -> Arc<Vec<scene::Toolpath>> {
    if ranges.is_empty() {
        return Arc::clone(toolpaths);
    }
    let paths = toolpaths
        .iter()
        .enumerate()
        .map(|(index, path)| {
            let mut path = path.clone();
            if ranges.iter().any(|range| range.toolpath == index) {
                path.opacity = path.opacity.min(path.selected_opacity * SELECTION_DIM_OPACITY);
            }
            path
        })
        .collect();
    Arc::new(paths)
}

/// How far a move must climb or drop to count as doing so, millimetres.
const LEVEL: f32 = 1e-3;
/// How much of its drop a move may cover sideways and still be a vertical one, as a share.
const VERTICAL: f32 = 0.01;

/// The moves of each operation in turn (consecutive moves with the same operation), with its
/// index into `operations`; the whole program, of no operation, when the moves do not say.
fn operation_ranges(data: &DrawnMoves) -> Vec<(Option<u16>, Range<usize>)> {
    let n = data.len().min(data.from.len()).min(data.to.len()).min(data.kind.len());
    let mut ranges = Vec::new();
    if data.operation.len() < n {
        ranges.push((None, 0..n));
        return ranges;
    }
    let mut start = 0;
    for i in 1..=n {
        if i == n || data.operation.get(i) != data.operation.get(start) {
            ranges.push((data.operation.get(start).copied(), start..i));
            start = i;
        }
    }
    ranges
}

/// Whether operation `index` probes: it has a probing, touch-off or scan section.
pub(super) fn probes(data: &ToolpathData, index: u16) -> bool {
    data.sections.iter().any(|section| {
        section.operation == index
            && matches!(section.kind, SectionKind::Probe | SectionKind::SingleSurface | SectionKind::Scan)
    })
}

/// A probing operation's moves: its feeds probe too, its rapids stay.
fn as_probing(kinds: &mut [scene::MoveKind]) {
    use scene::MoveKind as K;
    for kind in kinds.iter_mut().filter(|kind| matches!(kind, K::Feed | K::Arc)) {
        *kind = K::Probe;
    }
}

/// How far a probe may move between two touches of one group (the retract between them), mm:
/// longer travel starts another group.
const TOUCH_GAP: f32 = 3.0;

/// How close two touches' ends may be and still be one touch (a fast and a slow search), mm.
const SAME_TOUCH: f32 = 0.05;

/// A cone where each search of a probing operation touches, pointing along it: the end of each
/// probing move (`MoveKind::Probe`, a G38 search or a firmware routine's); a slower search of
/// the same touch adds no cone, and a trace's feeds touch nothing.
fn touch_cones(
    from: &[[f32; 3]],
    to: &[[f32; 3]],
    kinds: &[MoveKind],
    range: Range<usize>,
    cones: &mut Vec<scene::Cone>,
) {
    let first = cones.len();
    for i in range {
        if kinds.get(i) != Some(&MoveKind::Probe) {
            continue;
        }
        let along = Vec3::from(to[i]) - Vec3::from(from[i]);
        if along.length() <= 1e-3 {
            continue;
        }
        let at = Vec3::from(to[i]);
        if cones[first..].iter().any(|cone| Vec3::from(cone.at).distance(at) < SAME_TOUCH) {
            continue;
        }
        cones.push(scene::Cone {
            at: to[i],
            kind: scene::ConeKind::Touch,
            towards: along.normalize().into(),
        });
    }
}

/// A probing operation's touches in groups (a side's, the top's): the probing moves with the
/// short retracts between them, first and last move of each.
fn touch_groups(
    from: &[[f32; 3]],
    to: &[[f32; 3]],
    kinds: &[scene::MoveKind],
    range: Range<usize>,
) -> Vec<(usize, usize)> {
    let length = |i: usize| {
        let (a, b) = (from[i], to[i]);
        ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2) + (b[2] - a[2]).powi(2)).sqrt()
    };
    let mut groups: Vec<(usize, usize)> = Vec::new();
    let mut gap = 0.0_f32;
    for i in range {
        if kinds[i] == scene::MoveKind::Rapid {
            gap += length(i);
            continue;
        }
        match groups.last_mut() {
            Some(group) if gap <= TOUCH_GAP => group.1 = i,
            _ => groups.push((i, i)),
        }
        gap = 0.0;
    }
    groups
}

/// Move `i`'s climb (negative: a drop) and how far it goes sideways.
fn rise(from: &[[f32; 3]], to: &[[f32; 3]], i: usize) -> (f32, f32) {
    let (from, to) = (from[i], to[i]);
    (to[2] - from[2], (to[0] - from[0]).hypot(to[1] - from[1]))
}

/// The kinds of moves left out of a program (a ghost's), told apart as the program's are.
pub(super) fn ghost_kinds(from: &[[f32; 3]], to: &[[f32; 3]], kind: &[MoveKind]) -> Arc<[scene::MoveKind]> {
    let mut kinds: Vec<scene::MoveKind> = kind.iter().map(|&k| scene_kind(k)).collect();
    let n = kinds.len().min(from.len()).min(to.len());
    classify(from, to, 0..n, &mut kinds, &mut Vec::new());
    kinds.into()
}

/// Tells apart one operation's feeds in `kinds` (as the machine makes them so far) and adds its
/// cones; the moves at its entry and exit cones, where it has them.
fn classify(
    from: &[[f32; 3]],
    to: &[[f32; 3]],
    range: Range<usize>,
    kinds: &mut [scene::MoveKind],
    cones: &mut Vec<scene::Cone>,
) -> Option<(usize, usize)> {
    use scene::MoveKind as K;
    let feed = |k: K| matches!(k, K::Feed | K::Arc);
    // Down runs: from a steep drop on, while the feeds keep dropping; up runs, the same backwards.
    let mut down = false;
    for i in range.clone() {
        let (dz, side) = rise(from, to, i);
        down = feed(kinds[i]) && dz < -LEVEL && (down || -dz >= side);
        if down {
            kinds[i] = K::Plunge;
        }
    }
    let mut up = false;
    for i in range.clone().rev() {
        let (dz, side) = rise(from, to, i);
        up = feed(kinds[i]) && dz > LEVEL && (up || dz >= side);
        if up {
            kinds[i] = K::Retract;
        }
    }
    // Level feeds from a retract to the next plunge.
    let mut i = range.start;
    while i < range.end {
        let level = |j: usize| feed(kinds[j]) && rise(from, to, j).0.abs() <= LEVEL;
        if i > range.start && kinds[i - 1] == K::Retract && level(i) {
            let mut end = i;
            while end < range.end && level(end) {
                end += 1;
            }
            if end < range.end && kinds[end] == K::Plunge {
                kinds[i..end].fill(K::Link);
            }
            i = end.max(i + 1);
        } else {
            i += 1;
        }
    }
    // The cones: the top of the vertical moves into the first feed and out of the last.
    let entry = entry(from, to, kinds, range.clone())?;
    let last = range.clone().rev().find(|&j| made(kinds[j]))?;
    let mut exit = last;
    while exit + 1 < range.end && vertical(from, to, exit + 1, 1.0) {
        exit += 1;
    }
    cones.push(scene::Cone::end(from[entry], scene::ConeKind::Entry));
    cones.push(scene::Cone::end(to[exit], scene::ConeKind::Exit));
    Some((entry, exit))
}

/// Whether move `j` climbs (`sign` 1) or drops (-1) straight up or down.
fn vertical(from: &[[f32; 3]], to: &[[f32; 3]], j: usize, sign: f32) -> bool {
    let (dz, side) = rise(from, to, j);
    dz * sign > LEVEL && side <= dz.abs() * VERTICAL
}

/// Whether a move of `kind` is one the tool makes in the material: the tool setter's touches in
/// a tool change are not where it cuts.
fn made(kind: scene::MoveKind) -> bool {
    !matches!(kind, scene::MoveKind::Rapid | scene::MoveKind::Probe)
}

/// Where the moves `range` (told apart in `kinds`) come down to cut: the top of the vertical
/// moves into their first made one, where its entry cone stands; none without made moves.
pub(super) fn entry(
    from: &[[f32; 3]],
    to: &[[f32; 3]],
    kinds: &[scene::MoveKind],
    range: Range<usize>,
) -> Option<usize> {
    let mut entry = range.clone().find(|&j| kinds.get(j).is_some_and(|&k| made(k)))?;
    while entry > range.start && vertical(from, to, entry - 1, -1.0) {
        entry -= 1;
    }
    Some(entry)
}

/// How far a move may lie off a probe's line and still run along it, millimetres.
const ALONG: f32 = 1e-3;
/// How many moves back along its line a rapid looks for the probe it runs over.
const RETRACE_LOOKBACK: usize = 16;

/// Rapids that run back over a probe move, lying wholly on it (a routine's back-off and
/// retract, a lift from where a touch began), take its kind: drawn later, they would hide it.
/// Only the moves on the rapid's line just before it count, up to the first one off it.
fn retraced_probes(data: &DrawnMoves, kinds: &mut [scene::MoveKind]) {
    use scene::MoveKind as K;
    let point = |at: Option<&[f32; 3]>| at.map(|p| Vec3::from_array(*p));
    for i in 0..kinds.len() {
        if kinds[i] != K::Rapid {
            continue;
        }
        let (Some(a), Some(b)) = (point(data.from.get(i)), point(data.to.get(i))) else { continue };
        if a.distance(b) <= ALONG {
            continue;
        }
        for j in (i.saturating_sub(RETRACE_LOOKBACK)..i).rev() {
            let (Some(p), Some(q)) = (point(data.from.get(j)), point(data.to.get(j))) else { break };
            if !(on_line(p, a, b) && on_line(q, a, b)) {
                break;
            }
            if kinds[j] == K::Probe && on_segment(a, p, q) && on_segment(b, p, q) {
                kinds[i] = K::Probe;
                break;
            }
        }
    }
}

/// Whether `x` lies on the line through `a` and `b` (apart).
fn on_line(x: Vec3, a: Vec3, b: Vec3) -> bool {
    let direction = (b - a).normalize_or_zero();
    let offset = x - a;
    (offset - direction * offset.dot(direction)).length() <= ALONG
}

/// Whether `x` lies on the segment from `p` to `q`.
fn on_segment(x: Vec3, p: Vec3, q: Vec3) -> bool {
    let span = q - p;
    let length = span.length();
    if length <= ALONG {
        return x.distance(p) <= ALONG;
    }
    let along = (x - p).dot(span) / length;
    (-ALONG..=length + ALONG).contains(&along) && on_line(x, p, q)
}

fn scene_kind(kind: MoveKind) -> scene::MoveKind {
    match kind {
        MoveKind::Rapid => scene::MoveKind::Rapid,
        MoveKind::Feed => scene::MoveKind::Feed,
        MoveKind::Arc => scene::MoveKind::Arc,
        MoveKind::Probe => scene::MoveKind::Probe,
    }
}
