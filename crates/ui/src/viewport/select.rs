//! Selecting in a 3D view, one way for plain selection and for every purpose (`SelectionVm`):
//! what is under the pointer as its kinds let a click take it (`find`), stroked in the hover's
//! colour; the points of what is under the pointer while a purpose takes a point, dotted, the
//! one a click would take ringed (⌘ keeps them while the pointer moves to one); the face, edge
//! or vertex selected stroked in the selection's colour, with what it is and its measures in the
//! view's corner; the purpose's card, and Escape ending it.

use std::sync::Arc;

use egui::epaint::{Mesh, Vertex, WHITE_UV};
use egui::{Align2, Area, Color32, CursorIcon, Id, Order, Painter, Pos2, Rect, Response, Stroke, Ui, Vec2};
use openspindle_app::PickHit;
use openspindle_mesh::{MeshData, Rgba};
use openspindle_ports::composition::{BoundingBox, Curve, Entity, Geometry, PointRole, Surface, box_points};
use openspindle_present::{
    Anchor, BodyVm, Found, PickCursor, PickEdgeVm, PickPathsVm, SelectKinds, SelectionVm, ViewportVm,
};
use openspindle_scene::{
    Hit, HitTarget, Moves, Palette, PickId, Solid, Vec2 as SceneVec2, Vec3, pick_surface, pick_with,
    segment_distance,
};

use super::{in_view, pick, scene_point, screen};
use crate::widgets::{CardSize, ReadingLayout, marker_size};
use crate::{Intents, ids, theme, widgets};

/// What is under `at` (points from the view's top left) in a view `size` large, as the view's
/// selection lets a click take it, and what the points under the pointer are of: `held` while ⌘
/// keeps them, else what is there. Of the points offered and those of what is under the
/// pointer, the nearest on screen; else an edge offered, a path, a face, an edge or a vertex of
/// a body, or a whole. Toolpath moves are tested among `moves`.
pub(super) fn find(
    vm: &ViewportVm,
    at: Vec2,
    size: Vec2,
    moves: Moves<'_>,
    held: Option<Anchor>,
) -> (Option<Found>, Option<Anchor>) {
    let selection = &vm.selection;
    let kinds = selection.kinds;
    let (scene_at, scene_size) = (SceneVec2::new(at.x, at.y), SceneVec2::new(size.x, size.y));
    let anchor = match kinds.points {
        true => held.or_else(|| anchor_at(vm, scene_at, scene_size)),
        false => None,
    };
    // The points offered and those of the anchor, nearest first.
    let rect = Rect::from_min_size(Pos2::ZERO, size);
    let offered =
        selection.points.iter().enumerate().map(|(index, point)| (point.position, Found::Offered(index)));
    let of_anchor = anchor.iter().flat_map(|anchor| {
        anchor_points(vm, anchor)
            .into_iter()
            .map(|(at, role)| (at, Found::Point { anchor: anchor.clone(), at, role }))
    });
    let candidates = offered.chain(of_anchor).filter_map(|(position, found)| {
        let point = scene_point(position);
        let (shown, depth) = screen(&vm.camera, rect, point);
        in_view(&vm.camera, point).then_some((shown, depth, false, found))
    });
    if let Some(found) = super::nearest_on_screen(at.to_pos2(), pick::SNAP, candidates) {
        return (Some(found), anchor);
    }
    if let Some(index) = edge_at(vm, &selection.edges, scene_at, scene_size) {
        return (Some(Found::OfferedEdge(index)), anchor);
    }
    if let Some(found) = selection.paths.as_ref().and_then(|paths| path_at(vm, paths, at, size)) {
        return (Some(found), anchor);
    }
    if !(kinds.whole || kinds.faces || kinds.edges || kinds.vertices) {
        return (None, anchor);
    }
    let found =
        pick_with(&vm.scene, &vm.camera, vm.look.show_rapids, scene_at, scene_size, pick::LINE, moves)
            .and_then(|hit| {
                let entry = vm.picks.get(hit.pick?)?;
                let pick_hit = pick_hit(&hit)?;
                let entity = match hit.target {
                    HitTarget::Solid(solid) => entry
                        .body
                        .as_ref()
                        .and_then(|body| entity_at(vm, solid, body, &hit, scene_at, scene_size, kinds, false))
                        .map(|entity| Found::Entity { solid, pick: pick_hit.pick, entity }),
                    HitTarget::Overlay(_) | HitTarget::Move { .. } => None,
                };
                let whole = (kinds.whole && !entry.click.is_empty()).then_some(Found::Whole(pick_hit));
                entity.or(whole)
            });
    (found, anchor)
}

/// What a scene pick is, as the app hears it.
pub(super) fn pick_hit(hit: &openspindle_scene::Hit) -> Option<PickHit> {
    let (toolpath, move_index) = match hit.target {
        HitTarget::Move { toolpath, move_index } => (Some(toolpath), Some(move_index)),
        HitTarget::Solid(_) | HitTarget::Overlay(_) => (None, None),
    };
    let edge = hit.edge.map(|edge| edge.edge);
    let edge_end = hit.edge.and_then(|edge| edge.end).map(|end| end as u32);
    Some(PickHit { pick: hit.pick?, toolpath, move_index, face: hit.face, edge, edge_end })
}

/// What the points under the pointer are of: the vertex, the edge or the face of the body of
/// the solid there (one a purpose takes points on), else the solid whole.
fn anchor_at(vm: &ViewportVm, at: SceneVec2, size: SceneVec2) -> Option<Anchor> {
    let hit = pick_with(&vm.scene, &vm.camera, vm.look.show_rapids, at, size, pick::LINE, Moves::Only(&[]))?;
    let HitTarget::Solid(solid) = hit.target else { return None };
    let pick = hit.pick?;
    if vm.selection.anchors.as_ref().is_some_and(|anchors| !anchors.contains(&pick)) {
        return None;
    }
    let body = vm.picks.get(pick).and_then(|entry| entry.body.as_ref());
    let entity = body.and_then(|body| entity_at(vm, solid, body, &hit, at, size, vm.selection.kinds, true));
    Some(Anchor { solid, pick, entity })
}

/// How far behind the surface under the pointer a vertex or an edge of a body may be and still
/// be taken there, mm: one bounding that surface lies on it.
const BEHIND: f32 = 0.5;

/// How far off a plane a point of the surface under the pointer may be and lie on it, mm.
const ON_PLANE: f64 = 0.01;

/// What of `body` (the solid `solid`'s) the pick `hit` at `at` is, as `kinds` lets a click take
/// it (`any`: whatever it is). Where the solid's mesh names its faces and edges, as they are
/// there; else as the body's own are: the vertex near the pointer on screen, else the line,
/// else the plane the point under the pointer lies on, none hidden behind the surface there.
#[allow(clippy::too_many_arguments)]
fn entity_at(
    vm: &ViewportVm,
    solid: usize,
    body: &BodyVm,
    hit: &Hit,
    at: SceneVec2,
    size: SceneVec2,
    kinds: SelectKinds,
    any: bool,
) -> Option<Entity> {
    let solid = vm.scene.solids.get(solid)?;
    if solid.mesh.as_ref().is_some_and(|mesh| !mesh.faces.is_empty()) {
        return body.entity(&pick_hit(hit)?, kinds, any);
    }
    let geometry = &body.geometry;
    let camera = &vm.camera;
    let point = |p: [f64; 3]| scene_point(body.frame.apply(p));
    let front = camera.depth(hit.point) + BEHIND;
    let shown = |p: Vec3| (in_view(camera, p) && camera.depth(p) <= front).then(|| camera.project(p, size));
    let vertex = (any || kinds.vertices)
        .then(|| {
            geometry
                .vertices
                .iter()
                .position(|vertex| shown(point(*vertex)).is_some_and(|on| on.distance(at) <= pick::LINE))
        })
        .flatten()
        .map(|index| Entity::Vertex(index as u32));
    let edge = (any || kinds.edges)
        .then(|| {
            geometry.edges.iter().position(|edge| {
                let ends = edge.vertices.map(|vertex| geometry.vertices.get(vertex as usize).copied());
                let (Curve::Line, [Some(from), Some(to)]) = (edge.curve, ends) else { return false };
                let (from, to) = (point(from), point(to));
                let (Some(a), Some(b)) = (shown(from), shown(to)) else { return false };
                segment_distance(a, b, at) <= pick::LINE
            })
        })
        .flatten()
        .map(|index| Entity::Edge(index as u32));
    let local = body.frame.local(hit.point.to_array().map(f64::from));
    let face = (any || kinds.faces)
        .then(|| {
            geometry.faces.iter().position(|face| match face.surface {
                Surface::Plane { location, normal } => {
                    let off: f64 = (0..3).map(|axis| (local[axis] - location[axis]) * normal[axis]).sum();
                    off.abs() <= ON_PLANE
                }
                _ => false,
            })
        })
        .flatten()
        .map(|index| Entity::Face(index as u32));
    vertex.or(edge).or(face)
}

/// The points of what `anchor` is, in the scene: its body's on its vertex, edge or face, else
/// those of the solid's box.
fn anchor_points(vm: &ViewportVm, anchor: &Anchor) -> Vec<([f64; 3], PointRole)> {
    let Some(solid) = vm.scene.solids.get(anchor.solid) else { return Vec::new() };
    let body = vm.picks.get(anchor.pick).and_then(|entry| entry.body.as_ref());
    if let (Some(entity), Some(body)) = (&anchor.entity, body) {
        let points = body.geometry.points_of(entity).into_iter();
        return points.map(|point| (body.frame.apply(point.position), point.role)).collect();
    }
    let bounds = local_bounds(solid);
    let points = box_points(&BoundingBox::new(bounds.0.map(f64::from), bounds.1.map(f64::from)));
    points.into_iter().map(|point| (placed(solid, point.position), point.role)).collect()
}

/// A solid's box in its own frame.
fn local_bounds(solid: &Solid) -> ([f32; 3], [f32; 3]) {
    let bounds = solid.mesh.as_ref().map_or(solid.fallback, |mesh| mesh.bounds);
    (bounds.min.to_array(), bounds.max.to_array())
}

/// A point of a solid's body (its own frame) in the scene.
fn placed(solid: &Solid, at: [f64; 3]) -> [f64; 3] {
    let point = Vec3::new(at[0] as f32, at[1] as f32, at[2] as f32);
    solid.placement.transform_point3(point).to_array().map(f64::from)
}

/// The offered edge nearest the pointer on screen, within reach (`edgeAt`), by its index.
fn edge_at(vm: &ViewportVm, edges: &[PickEdgeVm], at: SceneVec2, size: SceneVec2) -> Option<usize> {
    let on_screen = |p: [f64; 3]| vm.camera.project(scene_point(p), size);
    let mut best: Option<(f32, usize)> = None;
    for (index, edge) in edges.iter().enumerate() {
        if !in_view(&vm.camera, scene_point(edge.start)) || !in_view(&vm.camera, scene_point(edge.end)) {
            continue;
        }
        let distance = segment_distance(on_screen(edge.start), on_screen(edge.end), at);
        if distance < best.map_or(pick::EDGE, |(nearest, _)| nearest) {
            best = Some((distance, index));
        }
    }
    best.map(|(_, index)| index)
}

/// The path under the pointer where the paths lie (`partAt` with `inside`): the one whose cuts
/// pass nearest, within a few points, else the smallest whose cuts lie around the pointer.
fn path_at(vm: &ViewportVm, paths: &PickPathsVm, at: Vec2, size: Vec2) -> Option<Found> {
    let parts = paths.parts()?;
    let size = SceneVec2::new(size.x, size.y);
    let ray = vm.camera.ray(SceneVec2::new(at.x, at.y), size);
    // Where the ray meets the work XY plane.
    let wcs = &paths.wcs;
    let normal = scene_point(wcs.z);
    let across = normal.dot(ray.dir);
    if across.abs() < 1e-6 {
        return None;
    }
    let t = normal.dot(scene_point(wcs.origin) - ray.origin) / across;
    if t < 0.0 {
        return None;
    }
    let hit = ray.at(t);
    let scene = hit.to_array().map(f64::from);
    // The paths lie in one plane, so the points reach as far for each.
    let one = vm.camera.project(hit, size);
    let along = vm.camera.project(hit + scene_point(wcs.x), size);
    let per_mm = f64::from(one.distance(along)).max(1e-6);
    let reach = pick::PART / per_mm;
    let [x, y, _] = wcs.local(scene);
    let mut nearest: Option<(f64, usize)> = None;
    let mut around: Option<(f64, usize)> = None;
    for (index, [min, max]) in parts.bounds.iter().enumerate() {
        if x < min[0] - reach || x > max[0] + reach || y < min[1] - reach || y > max[1] + reach {
            continue;
        }
        let away = parts.cuts.get(index).map_or(f64::INFINITY, |cuts| nearest_cut(cuts, x, y));
        if away <= reach && nearest.is_none_or(|(distance, _)| away < distance) {
            nearest = Some((away, index));
        }
        let area = (max[0] - min[0]) * (max[1] - min[1]);
        if around.is_none_or(|(smallest, _)| area < smallest) {
            around = Some((area, index));
        }
    }
    let (_, index) = nearest.or(around)?;
    Some(Found::Path { index: u32::try_from(index).ok()?, at: scene })
}

/// How far a point lies from the nearest of cuts given as four numbers each (`nearestCut`).
fn nearest_cut(cuts: &[f32], x: f64, y: f64) -> f64 {
    let mut nearest = f64::INFINITY;
    for cut in cuts.as_chunks::<4>().0 {
        let [ax, ay, bx, by] = cut.map(f64::from);
        let (dx, dy) = (bx - ax, by - ay);
        let length = dx * dx + dy * dy;
        let along = match length > 0.0 {
            true => (((x - ax) * dx + (y - ay) * dy) / length).clamp(0.0, 1.0),
            false => 0.0,
        };
        nearest = nearest.min((x - (ax + along * dx)).hypot(y - (ay + along * dy)));
    }
    nearest
}

/// What a wheel or pinch at `at` (points from the view's top left) zooms about: the point of the
/// surface under it, as the view picks solids (through see-through stock). None off the solids.
pub(super) fn zoom_pivot(vm: &ViewportVm, at: SceneVec2, size: SceneVec2) -> Option<Vec3> {
    pick_surface(&vm.scene, &vm.camera, at, size).map(|hit| hit.point)
}

/// Draws the selection over the view at `rect`: the selected face, edge or vertex, what is
/// under the pointer (`found`, `anchor`) and the points offered; says beside the pointer what a
/// click would take, with the cursor; then the readout, the purpose's card and Escape.
#[allow(clippy::too_many_arguments)]
pub(super) fn paint(
    ui: &Ui,
    response: &Response,
    rect: Rect,
    vm: &ViewportVm,
    palette: &Palette,
    found: Option<&Found>,
    anchor: Option<&Anchor>,
    out: &mut Intents,
) {
    let ctx = ui.ctx();
    let t = theme::tokens(ctx);
    let id = Id::unique(ids::VIEWPORT).with(vm.id).with("selection");
    let painter = super::marks_painter(ctx, id.with("strokes"), rect);
    let (selected_colour, hover_colour) = (colour(palette.selection), colour(palette.hover));
    let selection = &vm.selection;
    let stroke = |painter: &Painter, solid: usize, entity: Option<&Entity>, pick: PickId, colour: Color32| {
        let Some(solid) = vm.scene.solids.get(solid) else { return };
        let body = vm.picks.get(pick).and_then(|entry| entry.body.as_ref());
        let vertex = match (entity, body) {
            (Some(Entity::Vertex(index)), Some(body)) => body.geometry.vertices.get(*index as usize).copied(),
            _ => None,
        };
        let outline = outline(ctx, solid, body, entity);
        draw_outline(painter, rect, vm, solid, &outline, colour);
        if let Some(at) = vertex.zip(body).map(|(at, body)| scene_point(body.frame.apply(at)))
            && in_view(&vm.camera, at)
        {
            let (shown, _) = screen(&vm.camera, rect, at);
            widgets::marker_dot(painter, shown, marker_size::TARGET / 2.0, colour, t.marker_rim);
        }
    };
    // What is selected, then what is under the pointer over it.
    if let Some(selected) = &selection.selected
        && let Some(solid) = vm.scene.solids.iter().position(|solid| solid.pick == Some(selected.pick))
    {
        stroke(&painter, solid, Some(&selected.entity), selected.pick, selected_colour);
    }
    match found {
        Some(Found::Entity { solid, pick, entity }) => {
            stroke(&painter, *solid, Some(entity), *pick, hover_colour)
        }
        Some(Found::OfferedEdge(index)) => {
            if let Some(edge) = selection.edges.get(*index) {
                let ends = [edge.start, edge.end].map(scene_point);
                if ends.iter().all(|end| in_view(&vm.camera, *end)) {
                    let [a, b] = ends.map(|end| screen(&vm.camera, rect, end).0);
                    painter.line_segment([a, b], Stroke::new(hairline(ctx), hover_colour));
                }
            }
        }
        _ => {}
    }
    if let Some(anchor) = anchor {
        // A whole is outlined by its box.
        stroke(&painter, anchor.solid, anchor.entity.as_ref(), anchor.pick, hover_colour);
    }
    // The points offered and those of the anchor, the one a click would take ringed.
    let place = |position: [f64; 3]| {
        let point = scene_point(position);
        in_view(&vm.camera, point).then(|| screen(&vm.camera, rect, point).0)
    };
    let taken = match found {
        Some(Found::Point { at, .. }) => Some(*at),
        Some(Found::Offered(index)) => selection.points.get(*index).map(|point| point.position),
        _ => None,
    };
    if let Some(at) = taken.and_then(place) {
        widgets::marker_ring(&painter, at, marker_size::RING / 2.0, t.marker_target, t.marker_rim);
    }
    for at in selection.points.iter().filter_map(|point| place(point.position)) {
        widgets::marker_dot(&painter, at, marker_size::TARGET / 2.0, t.marker_target, t.marker_rim);
    }
    if let Some(anchor) = anchor {
        for (at, _) in anchor_points(vm, anchor) {
            if let Some(at) = place(at) {
                widgets::marker_dot(&painter, at, marker_size::TARGET / 2.0, t.marker_rim, hover_colour);
            }
        }
    }

    if response.hovered() {
        if let Some(text) = found.and_then(|found| selection.label(found)) {
            widgets::tooltip_at_pointer(response, &text);
        }
        let cursor = match (selection.cursor, found.is_some()) {
            (PickCursor::Crosshair, _) => Some(CursorIcon::Crosshair),
            (PickCursor::PointingHand, true) => Some(CursorIcon::PointingHand),
            (PickCursor::PointingHand, false) => Some(CursorIcon::Crosshair),
            (PickCursor::Default, _) => None,
        };
        if let Some(cursor) = cursor {
            ctx.set_cursor_icon(cursor);
        }
    }
    readout(ctx, id, vm, rect);
    if let Some(card) = &selection.card {
        let description = super::hint_text(&card.hint, false, t.muted_foreground);
        super::view_hint(ctx, id, vm.id, rect, &card.title, description);
    }
    escape(ctx, selection, out);
}

/// What is selected and its measures, at the view's bottom right, clear of what is reserved
/// at its right (a flow's panel).
fn readout(ctx: &egui::Context, id: Id, vm: &ViewportVm, view: Rect) {
    let Some(readout) = &vm.selection.readout else { return };
    let right = super::room_right(ctx, vm.id, view);
    let area = Area::new(id.with("readout"))
        .order(Order::Middle)
        .pivot(Align2::RIGHT_BOTTOM)
        .fixed_pos(egui::pos2(right - theme::OVERLAY_INSET, view.bottom() - theme::OVERLAY_INSET))
        .interactable(false)
        .constrain(false);
    // One line, as wide as what it says.
    widgets::overlay_card(ctx, area, CardSize::Small, None, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = theme::space::S4;
            widgets::card_title(ui, &readout.title);
            for reading in &readout.readings {
                widgets::reading_with(ui, reading, ReadingLayout::Inline);
            }
        });
    });
}

/// Escape ends a purpose, unless a field, a menu or a dialog has the keyboard.
fn escape(ctx: &egui::Context, selection: &SelectionVm, out: &mut Intents) {
    let Some(end) = &selection.end else { return };
    let pressed = ctx.input(|i| i.key_pressed(egui::Key::Escape) && !i.modifiers.command && !i.modifiers.alt);
    if pressed && super::keys_free(ctx) {
        out.push(end.clone());
    }
}

/// A theme colour of the viewer's palette, for the egui painter.
fn colour(rgba: Rgba) -> Color32 {
    Color32::from_rgba_unmultiplied(rgba.r, rgba.g, rgba.b, rgba.a)
}

/// A line one pixel wide, as the view's lines are.
fn hairline(ctx: &egui::Context) -> f32 {
    1.0 / ctx.pixels_per_point()
}

/// What strokes a face, an edge or a solid whole, in the solid's frame: the face's outline and
/// its triangles (filled lightly), the edge's line, the box's edges.
#[derive(Default)]
struct Outline {
    /// Each with the triangle of the face it bounds, where it bounds one: drawn while that
    /// faces the eye, so a face's far side stays hidden.
    lines: Vec<(Line, Option<Triangle>)>,
    triangles: Vec<[[f32; 3]; 3]>,
}

/// Two points of a solid, in its frame.
type Line = [[f32; 3]; 2];
/// Three points of a solid, in its frame.
type Triangle = [[f32; 3]; 3];

/// How many outlines the view keeps between frames: those of what is selected and under the
/// pointer.
const OUTLINES_KEPT: usize = 6;

/// The outline of `entity` of `solid` (None: the solid whole), kept between frames: a face's
/// takes going through its mesh.
fn outline(
    ctx: &egui::Context,
    solid: &Solid,
    body: Option<&BodyVm>,
    entity: Option<&Entity>,
) -> Arc<Outline> {
    // By what draws it: the mesh, the body, and the box of a solid drawn as its box.
    type Key = (usize, usize, [u32; 6], Option<Entity>);
    type Kept = Vec<(Key, Arc<Outline>)>;
    let mesh = solid.mesh.as_ref().map_or(0, |mesh| Arc::as_ptr(mesh) as usize);
    let of_body = body.map_or(0, |body| Arc::as_ptr(&body.geometry) as usize);
    let (min, max) = (solid.fallback.min.to_array(), solid.fallback.max.to_array());
    let boxed = [min[0], min[1], min[2], max[0], max[1], max[2]].map(f32::to_bits);
    let key = (mesh, of_body, boxed, entity.cloned());
    let id = Id::unique(ids::VIEWPORT).with("outlines");
    let mut kept: Kept = ctx.data(|d| d.get_temp(id)).unwrap_or_default();
    if let Some((_, outline)) = kept.iter().find(|(held, _)| *held == key) {
        return Arc::clone(outline);
    }
    let made = Arc::new(make_outline(solid.mesh.as_deref(), body, solid, entity));
    kept.insert(0, (key, Arc::clone(&made)));
    kept.truncate(OUTLINES_KEPT);
    ctx.data_mut(|d| d.insert_temp(id, kept));
    made
}

fn make_outline(
    mesh: Option<&MeshData>,
    body: Option<&BodyVm>,
    solid: &Solid,
    entity: Option<&Entity>,
) -> Outline {
    // A mesh that names no faces draws none of the body's: its own lines show them, in the
    // solid's frame as a mesh's are.
    let named = mesh.filter(|mesh| !mesh.faces.is_empty());
    let to_solid = solid.placement.inverse();
    let line = |body: &BodyVm, edge: u32| {
        let geometry: &Geometry = &body.geometry;
        let edge = geometry.edges.get(edge as usize)?;
        let [from, to] = edge.vertices.map(|vertex| geometry.vertices.get(vertex as usize).copied());
        let point = |p: [f64; 3]| to_solid.transform_point3(scene_point(body.frame.apply(p))).to_array();
        matches!(edge.curve, Curve::Line).then_some([point(from?), point(to?)])
    };
    match (entity, named, body) {
        (Some(Entity::Face(face)), None, Some(body)) => {
            let edges = body.geometry.faces.get(*face as usize).map_or(&[][..], |face| &face.edges[..]);
            let lines: Vec<[[f32; 3]; 2]> = edges.iter().filter_map(|edge| line(body, *edge)).collect();
            // Filled as a fan from its first corner, its lines in their loop's order: a face
            // of a body with no mesh of its own is a plane its lines bound, as a box's.
            let corners = face_loop(&lines);
            // Counter-clockwise from outside, as a mesh's are: about its plane's outward normal.
            let outward = match body.geometry.faces.get(*face as usize).map(|face| face.surface) {
                Some(Surface::Plane { normal, .. }) => {
                    to_solid.transform_vector3(scene_point(body.frame.turn(normal)))
                }
                _ => Vec3::ZERO,
            };
            let turned = |[a, b, c]: [[f32; 3]; 3]| {
                let (pa, pb, pc) = (Vec3::from_array(a), Vec3::from_array(b), Vec3::from_array(c));
                match (pb - pa).cross(pc - pa).dot(outward) < 0.0 {
                    true => [a, c, b],
                    false => [a, b, c],
                }
            };
            let triangles: Vec<[[f32; 3]; 3]> = match corners.split_first() {
                Some((first, rest)) => {
                    rest.windows(2).map(|pair| turned([*first, pair[0], pair[1]])).collect()
                }
                None => Vec::new(),
            };
            // Its lines show while the plane faces the eye.
            let facing = triangles.first().copied();
            Outline { lines: lines.into_iter().map(|line| (line, facing)).collect(), triangles }
        }
        (Some(Entity::Edge(edge)), None, Some(body)) => Outline {
            lines: line(body, *edge).into_iter().map(|line| (line, None)).collect(),
            triangles: Vec::new(),
        },
        _ => mesh_outline(named, solid, entity),
    }
}

/// The corners of the loop `lines` make, in its order (each line's end the next one's start,
/// either way round); empty where they make none.
fn face_loop(lines: &[[[f32; 3]; 2]]) -> Vec<[f32; 3]> {
    let Some(&[start, mut at]) = lines.first() else { return Vec::new() };
    let mut corners = vec![start];
    let mut used = vec![false; lines.len()];
    used[0] = true;
    while at != start {
        corners.push(at);
        let next = lines.iter().enumerate().find_map(|(index, [a, b])| match used[index] {
            true => None,
            false if *a == at => Some((index, *b)),
            false if *b == at => Some((index, *a)),
            false => None,
        });
        let Some((index, end)) = next else { return Vec::new() };
        used[index] = true;
        at = end;
    }
    corners
}

fn mesh_outline(mesh: Option<&MeshData>, solid: &Solid, entity: Option<&Entity>) -> Outline {
    match (entity, mesh) {
        (Some(Entity::Face(face)), Some(mesh)) => {
            let corner = |k: u32| mesh.positions.get(k as usize).copied();
            let triangles = mesh
                .indices
                .as_chunks::<3>()
                .0
                .iter()
                .zip(&mesh.faces)
                .filter(|(_, of)| **of == *face)
                .filter_map(|([a, b, c], _)| Some([corner(*a)?, corner(*b)?, corner(*c)?]))
                .collect();
            let lines = mesh.face_outline(*face).into_iter().map(|(side, triangle)| (side, Some(triangle)));
            Outline { lines: lines.collect(), triangles }
        }
        (Some(Entity::Edge(edge)), Some(mesh)) => {
            let lines = mesh.edge_lines(*edge).into_iter().map(|line| (line, None));
            Outline { lines: lines.collect(), triangles: Vec::new() }
        }
        (Some(_), _) => Outline::default(),
        (None, _) => {
            let (min, max) = local_bounds(solid);
            let corner =
                |i: usize| [0, 1, 2].map(|axis| if i & (1 << axis) == 0 { min[axis] } else { max[axis] });
            let mut lines = Vec::new();
            for i in 0..8 {
                for axis in 0..3 {
                    if i & (1 << axis) == 0 {
                        lines.push(([corner(i), corner(i | (1 << axis))], None));
                    }
                }
            }
            Outline { lines, triangles: Vec::new() }
        }
    }
}

/// `outline` of `solid` over the view at `rect`, in `colour`: its triangles facing the eye
/// filled lightly, its lines a pixel wide.
fn draw_outline(
    painter: &Painter,
    rect: Rect,
    vm: &ViewportVm,
    solid: &Solid,
    outline: &Outline,
    colour: Color32,
) {
    let ctx = painter.ctx();
    let at = |p: [f32; 3]| solid.placement.transform_point3(Vec3::from_array(p));
    let shown = |p: Vec3| in_view(&vm.camera, p).then(|| screen(&vm.camera, rect, p).0);
    if !outline.triangles.is_empty() {
        let fill = colour.gamma_multiply(FACE_FILL);
        let mut mesh = Mesh::default();
        for triangle in &outline.triangles {
            let Some([a, b, c]) = triangle
                .map(|p| shown(at(p)))
                .iter()
                .copied()
                .collect::<Option<Vec<Pos2>>>()
                .and_then(|points| <[Pos2; 3]>::try_from(points).ok())
            else {
                continue;
            };
            if !facing([Some(a), Some(b), Some(c)]) {
                continue;
            }
            let first = mesh.vertices.len() as u32;
            for point in [a, b, c] {
                mesh.vertices.push(Vertex { pos: point, uv: WHITE_UV, color: fill });
            }
            mesh.indices.extend([first, first + 1, first + 2]);
        }
        painter.add(mesh);
    }
    let stroke = Stroke::new(hairline(ctx), colour);
    for ([a, b], triangle) in &outline.lines {
        if triangle.is_some_and(|triangle| !facing(triangle.map(|p| shown(at(p))))) {
            continue;
        }
        if let (Some(a), Some(b)) = (shown(at(*a)), shown(at(*b))) {
            painter.line_segment([a, b], stroke);
        }
    }
}

/// Whether a triangle, where it shows on the screen, faces the eye: counter-clockwise from
/// outside, so clockwise on the screen (Y down). One not all in view does not.
fn facing(shown: [Option<Pos2>; 3]) -> bool {
    let [Some(a), Some(b), Some(c)] = shown else { return false };
    (b - a).x * (c - a).y - (b - a).y * (c - a).x < 0.0
}

/// How strongly a face under the pointer or selected is filled with its colour.
const FACE_FILL: f32 = 0.25;
