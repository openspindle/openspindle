//! The tool model during playback: each setup tool's shape
//! turned into solids once, the layer of them, and per frame which one shows where, with where
//! the probe touches next.

use std::collections::HashMap;
use std::sync::Arc;

use glam::Vec3;
use openspindle_app::AppState;
use openspindle_mesh::{Aabb, MeshData};
use openspindle_ports::{MoveKind, Outline, SetupId, Tool, ToolpathData};
use openspindle_scene::{LiveTool, Playback, Ray, Scene, ToolPart, ToolSolid, Touch};

use super::convert::arc_id;
use super::paths::PathCache;
use super::{SceneMemo, SceneSources};
use crate::tool_shape::{ToolPartRole, ToolShape, tool_shape};

/// Facets around the tool's axis.
const FACETS: usize = 48;
/// Outline corners sharper than this stay edges; gentler ones are shaded smooth.
const CREASE_ANGLE: f64 = 30.0;
/// Stands in for a tool whose record describes no shape: a cone this wide at the top and tip
/// and this long.
const MARKER: (f64, f64, f64) = (1.5, 0.5, 22.0);
/// How far behind the tip, millimetres, the probe's projection onto what it meets starts.
const PROJECTION_BACK_OFF: f32 = 1.0;

/// The tool models a scene can show, and what playback looks up per frame.
#[derive(Default)]
pub(super) struct ToolMemo {
    /// The outline and the tools' model meshes the layer was built for.
    outline: usize,
    meshes: Vec<usize>,
    /// The flow's probe's setup number and library tool id the layer was built for.
    flow_tool: Option<(i64, String)>,
    /// The layer's solids `(first, count)` of the flow's probe, by its number.
    flow: Option<(i64, (u32, u32))>,
    /// Each library tool's parts, by id, with the record and model mesh they were built from.
    built: HashMap<String, (Tool, Option<usize>, Vec<ToolSolid>)>,
    marker: Option<Arc<MeshData>>,
    pub(super) layer: Option<Arc<Vec<ToolSolid>>>,
    /// The layer's solids `(first, count)` of each setup's T number.
    ranges: HashMap<(SetupId, i64), (u32, u32)>,
    marker_range: (u32, u32),
    /// Each setup's toolpath, and the first move of each run of its probing moves.
    probes: HashMap<SetupId, (Arc<ToolpathData>, Arc<[u32]>)>,
}

impl ToolMemo {
    /// The layer's solids `(first, count)` of the tool `setup` runs as `number`: the marker for
    /// one whose record describes no shape.
    pub(super) fn parts(&self, plate: &SetupId, number: i64) -> (u32, u32) {
        let flow = self.flow.filter(|(held, _)| *held == number).map(|(_, range)| range);
        self.ranges.get(&(plate.clone(), number)).copied().or(flow).unwrap_or(self.marker_range)
    }
}

/// How a library tool is drawn, in its frame: its model's mesh (`model`), else the shape its record
/// describes; nothing for a record that describes none.
pub(crate) fn look(tool: &Tool, model: Option<&Arc<MeshData>>) -> Vec<ToolSolid> {
    match model {
        Some(mesh) => vec![ToolSolid { mesh: Arc::clone(mesh), part: ToolPart::Model }],
        None => tool_shape(tool).map(|shape| solids(&shape)).unwrap_or_default(),
    }
}

/// The parts of `shape` as solids in the tool's frame.
fn solids(shape: &ToolShape) -> Vec<ToolSolid> {
    shape
        .parts
        .iter()
        .map(|part| ToolSolid {
            mesh: Arc::new(lathe(&part.outline)),
            part: match part.role {
                ToolPartRole::Flutes => ToolPart::Flutes,
                ToolPartRole::Shaft => ToolPart::Shaft,
            },
        })
        .collect()
}

/// Keeps the tools layer and the probing runs for `outline` and its setups' toolpaths, rebuilding
/// a tool's solids only when its record or its model's mesh changed.
pub(super) fn refresh(
    memo: &mut ToolMemo,
    outline: &Arc<Outline>,
    paths: &HashMap<SetupId, PathCache>,
    sources: &dyn SceneSources,
    flow: Option<(i64, &str)>,
) {
    memo.probes.retain(|id, (data, _)| paths.get(id).is_some_and(|cache| Arc::ptr_eq(&cache.data, data)));
    for (id, cache) in paths {
        if !memo.probes.contains_key(id) {
            memo.probes.insert(id.clone(), (Arc::clone(&cache.data), probe_runs(&cache.data)));
        }
    }

    let outline_id = arc_id(outline);
    let meshes: Vec<usize> = outline
        .tools
        .iter()
        .map(|tool| tool.model_ref().and_then(|model| sources.mesh(&model)).map_or(0, arc_id))
        .collect();
    let flow_tool = flow.map(|(number, id)| (number, id.to_owned()));
    if memo.layer.is_some()
        && memo.outline == outline_id
        && memo.meshes == meshes
        && memo.flow_tool == flow_tool
    {
        return;
    }
    memo.meshes = meshes;
    memo.flow_tool = flow_tool;
    memo.outline = outline_id;
    let marker = Arc::clone(memo.marker.get_or_insert_with(|| {
        let (top, tip, length) = MARKER;
        Arc::new(lathe(&[[0.0, 0.0], [tip, 0.0], [top, length], [0.0, length]]))
    }));
    let mut layer = vec![ToolSolid { mesh: marker, part: ToolPart::Shaft }];
    memo.marker_range = (0, 1);
    memo.ranges.clear();
    // The tools the setups' tables hold by setup and number, then the flow's probe, which no
    // table holds until its operation is added.
    let held = outline.setups.iter().flat_map(|plate| {
        plate.tools.iter().filter_map(move |entry| {
            let (number, id) = (entry.number?, entry.tool.as_deref()?);
            Some((Some(plate.id.clone()), number, id))
        })
    });
    let flow = flow.map(|(number, id)| (None, number, id));
    let mut placed: HashMap<&str, (u32, u32)> = HashMap::new();
    let mut used: Vec<String> = Vec::new();
    memo.flow = None;
    for (plate, number, id) in held.chain(flow) {
        let range = match placed.get(id) {
            Some(range) => *range,
            None => {
                let Some(tool) = outline.tools.iter().find(|tool| tool.id == id) else { continue };
                let model = tool.model_ref().and_then(|model| sources.mesh(&model));
                let fresh = memo
                    .built
                    .get(id)
                    .is_none_or(|(record, built, _)| record != tool || built != &model.map(arc_id));
                if fresh {
                    let parts = look(tool, model);
                    memo.built.insert(id.to_owned(), (tool.clone(), model.map(arc_id), parts));
                }
                let Some((_, _, parts)) = memo.built.get(id) else { continue };
                if parts.is_empty() {
                    continue;
                }
                let first = u32::try_from(layer.len()).unwrap_or(u32::MAX);
                let range = (first, u32::try_from(parts.len()).unwrap_or(0));
                layer.extend(parts.iter().cloned());
                placed.insert(id, range);
                used.push(id.to_owned());
                range
            }
        };
        match plate {
            Some(plate) => {
                memo.ranges.insert((plate, number), range);
            }
            None => memo.flow = Some((number, range)),
        }
    }
    memo.built.retain(|id, _| used.contains(id));
    let same = memo.layer.as_ref().is_some_and(|old| {
        old.len() == layer.len()
            && old.iter().zip(&layer).all(|(a, b)| Arc::ptr_eq(&a.mesh, &b.mesh) && a.part == b.part)
    });
    if !same {
        memo.layer = Some(Arc::new(layer));
    }
}

/// The first move of each run of probing moves, rising.
fn probe_runs(data: &ToolpathData) -> Arc<[u32]> {
    let mut out = Vec::new();
    let mut previous = false;
    for (i, kind) in data.kind.iter().enumerate() {
        let probing = *kind == MoveKind::Probe;
        if probing && !previous {
            out.push(u32::try_from(i).unwrap_or(u32::MAX));
        }
        previous = probing;
    }
    out.into()
}

/// The tool making the move at `line`: that of the section it is in, else of the last section
/// before it that names one.
pub(super) fn tool_at(data: &ToolpathData, line: u32) -> Option<i64> {
    let sections = &data.sections;
    let after = sections.partition_point(|section| section.first_line <= line);
    sections[..after].iter().rev().find_map(|section| section.tool)
}

/// Whether the tool a setup runs as `number` is a probe: its number is the machine's probe slot,
/// or its library record is a probe's.
fn is_probe(outline: &Outline, plate: &SetupId, number: i64) -> bool {
    let Some(entry) = outline.setup(plate).and_then(|p| p.tools.iter().find(|e| e.number == Some(number)))
    else {
        return false;
    };
    let record = entry.tool.as_deref().and_then(|id| outline.tools.iter().find(|tool| tool.id == id));
    entry.probe_slot || record.is_some_and(|tool| tool.probe.is_some())
}

/// Which tool shows during `playback` and where its tip is, and where the probe touches next:
/// from the preview's move under way, or, during a job, from where the machine reports the tool.
pub(crate) fn live(
    state: &AppState,
    scene: &Scene,
    memo: &SceneMemo,
    playback: Option<Playback>,
) -> (Option<LiveTool>, Option<Touch>) {
    let none = (None, None);
    let Some(playback) = playback else { return none };
    let outline = &state.workspace.outline;
    let Some(plate) = outline.selected.as_ref() else { return none };
    let Some(path) = scene.toolpaths.get(playback.toolpath) else { return none };
    let Some((data, probes)) = memo.tools.probes.get(plate) else { return none };
    let (tip, tool, from_move) = match playback.current {
        Some(current) => {
            let i = current.index as usize;
            let (Some(from), Some(to), Some(&line)) = (data.from.get(i), data.to.get(i), data.line.get(i))
            else {
                return none;
            };
            let tip = Vec3::from_array(*from).lerp(Vec3::from_array(*to), current.fraction.clamp(0.0, 1.0));
            (tip, tool_at(data, line), current.index)
        }
        None => {
            let Some((tip, number)) = reported(state) else { return none };
            (tip, Some(number), playback.revealed)
        }
    };
    let Some(number) = tool else { return none };
    let at = path.placement.transform_point3(tip);
    let live_tool = placed(memo, plate, number, at);

    // The next probing move made with the tool on show: a probe's, or one the tool makes on a
    // tool setter.
    let probing_now = data.kind.get(from_move as usize) == Some(&MoveKind::Probe);
    let next = match probing_now {
        true => Some(from_move),
        false => probes.get(probes.partition_point(|&start| start < from_move)).copied(),
    };
    let next =
        next.filter(|&n| data.line.get(n as usize).is_some_and(|&line| tool_at(data, line) == Some(number)));
    let probe = is_probe(outline, plate, number);
    let touch = next.and_then(|n| {
        let (from, to) = path_ends(data, n as usize)?;
        let (from, to) = (path.placement.transform_point3(from), path.placement.transform_point3(to));
        let direction = (to - from).try_normalize()?;
        // A tool on a tool setter touches where its move ends.
        if !probe {
            return Some(Touch { at: to, normal: -direction });
        }
        let ray = Ray { origin: at - direction * PROJECTION_BACK_OFF, dir: direction };
        let hit = scene
            .solids
            .iter()
            .filter_map(|solid| {
                let bounds = solid.bounds();
                ray.hit_aabb(&bounds).map(|t| (t, bounds))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0));
        Some(match hit {
            Some((t, bounds)) => {
                let point = ray.at(t);
                Touch { at: point, normal: face_normal(&bounds, point, direction) }
            }
            // Where the tip meets the plane through the touch, facing back along the move.
            None => {
                let ahead = direction.dot(to - at).max(0.0);
                Touch { at: at + direction * ahead, normal: -direction }
            }
        })
    });
    (Some(live_tool), touch)
}

/// The tool the machine holds where it reports it, without playback: the Prepare view's while an
/// interactive flow is on, on the flow's `setup` whether or not its toolpath shows. Its machine
/// position on the setup's bed, which is fixed to the machine (`machine_table`), whatever the
/// work offset is. Only until the setup's table is known on the machine, its work position from the
/// setup's work origin, as its toolpath is drawn.
pub(crate) fn machine_tool(state: &AppState, memo: &SceneMemo, plate: &SetupId) -> Option<LiveTool> {
    let outline = &state.workspace.outline;
    let index = outline.setups.iter().position(|item| item.id == *plate)?;
    let held = outline.setups.get(index)?;
    let layout = memo.layout().get(index)?;
    let telemetry = state.machine.snapshot.telemetry.as_ref()?;
    let number = telemetry.tool_number().filter(|tool| *tool >= 0).map(i64::from)?;
    let tip = match held.assembly.machine_table.filter(|table| table.z_known()) {
        Some(table) => {
            let machine = telemetry.machine?;
            layout.table_point(table.from_machine([machine.x, machine.y, machine.z])?)
        }
        None => {
            let work = telemetry.work?;
            layout.lifted().transform_point3(Vec3::new(work.x as f32, work.y as f32, work.z as f32))
        }
    };
    Some(placed(memo, plate, number, tip))
}

/// Where the machine reports the tool's tip (work coordinates) and which tool it holds.
fn reported(state: &AppState) -> Option<(Vec3, i64)> {
    let telemetry = state.machine.snapshot.telemetry.as_ref()?;
    let work = telemetry.work?;
    let number = telemetry.tool_number().filter(|tool| *tool >= 0).map(i64::from)?;
    Some((Vec3::new(work.x as f32, work.y as f32, work.z as f32), number))
}

/// Setup tool `number`'s solids (the marker for one the layer lacks) with its tip at `at`.
fn placed(memo: &SceneMemo, plate: &SetupId, number: i64, at: Vec3) -> LiveTool {
    let (first, count) = memo.tools.parts(plate, number);
    LiveTool { first, count, tip: at }
}

fn path_ends(data: &ToolpathData, i: usize) -> Option<(Vec3, Vec3)> {
    Some((Vec3::from_array(*data.from.get(i)?), Vec3::from_array(*data.to.get(i)?)))
}

/// The normal of the face of `bounds` that `point` lies on, facing against `direction`.
fn face_normal(bounds: &Aabb, point: Vec3, direction: Vec3) -> Vec3 {
    let distances = [
        ((point.x - bounds.min.x).abs(), Vec3::NEG_X),
        ((point.x - bounds.max.x).abs(), Vec3::X),
        ((point.y - bounds.min.y).abs(), Vec3::NEG_Y),
        ((point.y - bounds.max.y).abs(), Vec3::Y),
        ((point.z - bounds.min.z).abs(), Vec3::NEG_Z),
        ((point.z - bounds.max.z).abs(), Vec3::Z),
    ];
    let normal = distances.iter().min_by(|a, b| a.0.total_cmp(&b.0)).map_or(-direction, |(_, n)| *n);
    if normal.dot(direction) > 0.0 { -normal } else { normal }
}

/// The outline for the lathe: a corner sharper than `CREASE_ANGLE` is given twice, so each of
/// its edges keeps its own normal.
fn lathe_points(outline: &[[f64; 2]]) -> Vec<[f64; 2]> {
    let mut points = Vec::with_capacity(outline.len() * 2);
    for (i, &point) in outline.iter().enumerate() {
        points.push(point);
        if i == 0 || i + 1 == outline.len() {
            continue;
        }
        let (previous, next) = (outline[i - 1], outline[i + 1]);
        let incoming = [point[0] - previous[0], point[1] - previous[1]];
        let outgoing = [next[0] - point[0], next[1] - point[1]];
        let lengths = incoming[0].hypot(incoming[1]) * outgoing[0].hypot(outgoing[1]);
        if lengths <= 0.0 {
            continue;
        }
        let cos = ((incoming[0] * outgoing[0] + incoming[1] * outgoing[1]) / lengths).clamp(-1.0, 1.0);
        if cos.acos() > CREASE_ANGLE.to_radians() {
            points.push(point);
        }
    }
    points
}

/// A solid of revolution of `outline` (radius, height) about +Z
/// with `FACETS` facets: each point's normal is its two edges' average, the ring at a sharp
/// corner given twice so that each edge keeps its own. The rings at sharp corners are its
/// creases.
fn lathe(outline: &[[f64; 2]]) -> MeshData {
    let points = lathe_points(outline);
    let n = points.len();
    let mut mesh = MeshData::default();
    if n < 2 {
        return mesh;
    }
    // Each point's normal in the outline's plane (radial, up), as LatheGeometry sums them.
    let edge = |i: usize| {
        let (a, b) = (points[i], points[i + 1]);
        [b[1] - a[1], -(b[0] - a[0])]
    };
    let mut normals = Vec::with_capacity(n);
    let mut previous = edge(0);
    normals.push(previous);
    for i in 1..n - 1 {
        let current = edge(i);
        normals.push([current[0] + previous[0], current[1] + previous[1]]);
        previous = current;
    }
    normals.push(previous);

    let mut radius = 0.0_f32;
    let mut height = (f32::MAX, f32::MIN);
    for (point, normal) in points.iter().zip(&normals) {
        let length = normal[0].hypot(normal[1]);
        let (nr, nz) = if length > 0.0 { (normal[0] / length, normal[1] / length) } else { (0.0, 0.0) };
        let (r, z) = (point[0] as f32, point[1] as f32);
        radius = radius.max(r);
        height = (height.0.min(z), height.1.max(z));
        for facet in 0..=FACETS {
            let phi = std::f32::consts::TAU * facet as f32 / FACETS as f32;
            let (sin, cos) = phi.sin_cos();
            mesh.positions.push([r * cos, r * sin, z]);
            mesh.normals.push([nr as f32 * cos, nr as f32 * sin, nz as f32]);
        }
    }
    let ring = FACETS as u32 + 1;
    for j in 0..n as u32 - 1 {
        for i in 0..FACETS as u32 {
            let a = j * ring + i;
            let (b, c, d) = (a + 1, a + ring + 1, a + ring);
            mesh.indices.extend([a, b, c, a, c, d]);
        }
    }
    // A point given twice is a sharp corner: its ring is a crease.
    for j in 0..n - 1 {
        if points[j] == points[j + 1] && points[j][0] > 0.0 {
            let r = points[j][0] as f32;
            let z = points[j][1] as f32;
            for facet in 0..FACETS {
                let at = |k: usize| {
                    let phi = std::f32::consts::TAU * k as f32 / FACETS as f32;
                    [r * phi.cos(), r * phi.sin(), z]
                };
                mesh.creases.push([at(facet), at(facet + 1)]);
            }
        }
    }
    mesh.bounds = Aabb::new(Vec3::new(-radius, -radius, height.0), Vec3::new(radius, radius, height.1));
    mesh
}
