//! Picking on the CPU: rays from the viewport against solids' surfaces, and lines within a
//! tolerance on screen.

use glam::{Vec2, Vec3};

use openspindle_mesh::Aabb;

use crate::camera::OrbitCamera;
use crate::scene::{MoveKind, PickId, Scene, Solid};

/// A half-line in the scene.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ray {
    pub origin: Vec3,
    /// Unit length.
    pub dir: Vec3,
}

impl Ray {
    pub fn at(&self, t: f32) -> Vec3 {
        self.origin + self.dir * t
    }

    /// Where it enters `bounds` (its distance along the ray), or `None` if it misses it. A ray
    /// starting inside hits at 0.
    pub fn hit_aabb(&self, bounds: &Aabb) -> Option<f32> {
        entry(self, bounds, 0.0)
    }
}

impl OrbitCamera {
    /// The ray through `at` (points from the view's top left) in a view `size` points large:
    /// from the eye in perspective; orthographic, from the near plane along the view direction.
    pub fn ray(&self, at: Vec2, size: Vec2) -> Ray {
        let per_point = self.world_per_point(size.y);
        let (right, up) = self.axes();
        let offset = at - size * 0.5;
        let on_screen = self.target + (right * offset.x - up * offset.y) * per_point;
        let back = self.back();
        if self.perspective() {
            let eye = self.eye();
            return Ray { origin: eye, dir: (on_screen - eye).normalize_or(-back) };
        }
        let (near, _) = self.near_far();
        Ray { origin: on_screen + back * (self.distance - near), dir: -back }
    }
}

/// How far `p` is from the segment `a`–`b` (all on screen).
pub fn segment_distance(a: Vec2, b: Vec2, p: Vec2) -> f32 {
    p.distance(a.lerp(b, nearest_along(a, b, p)))
}

/// How far along `a`–`b` (0–1) the point nearest `p` is.
fn nearest_along(a: Vec2, b: Vec2, p: Vec2) -> f32 {
    let ab = b - a;
    let length2 = ab.length_squared();
    if length2 > 0.0 { ((p - a).dot(ab) / length2).clamp(0.0, 1.0) } else { 0.0 }
}

/// What a pick found.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hit {
    /// The id of what was hit (a move's is its toolpath's, if it has one).
    pub pick: Option<PickId>,
    pub target: HitTarget,
    /// Where, in the scene: the point of a solid's surface, or the nearest point of a line.
    pub point: Vec3,
    /// The face of a solid's model's geometry there (`SurfaceHit::face`); None for a line.
    pub face: Option<u32>,
    /// The edge of a solid's model's geometry within the tolerance on screen, on or in front of
    /// its surface there (`MeshData::edges`); None for a line, or a mesh without edges.
    pub edge: Option<EdgeHit>,
}

/// An edge of a solid's model's geometry near the pointer, and which of its ends is too: its
/// first point (0) or its last (1), where a vertex is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EdgeHit {
    pub edge: u32,
    pub end: Option<usize>,
}

/// How far behind the surface under the pointer an edge may be and still be picked there, mm:
/// an edge bounding that face lies on it, so only the tessellation sets it apart.
const EDGE_DEPTH: f32 = 0.5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HitTarget {
    /// An index into `Scene::solids`.
    Solid(usize),
    /// An index into `Scene::overlays`.
    Overlay(usize),
    /// A move of one of `Scene::toolpaths`.
    Move { toolpath: usize, move_index: u32 },
}

/// The toolpath moves a pick tests.
#[derive(Debug, Clone, Copy)]
pub enum Moves<'a> {
    /// Every move of every toolpath.
    All,
    /// Only these (toolpath, move) pairs: the ones drawn near the pointer, as the viewer's id
    /// image has them. Pairs past the scene's toolpaths or moves are skipped.
    Only(&'a [(usize, u32)]),
}

/// What is under `at` (points from the view's top left) in a view `size` points large, in the
/// order the viewer draws over each other: overlay lines with a pick id, then toolpath moves
/// (rapids only with `show_rapids`), each within `tolerance` points; then the surface of a solid
/// with a pick id ([`pick_surface`]).
pub fn pick(
    scene: &Scene,
    camera: &OrbitCamera,
    show_rapids: bool,
    at: Vec2,
    size: Vec2,
    tolerance: f32,
) -> Option<Hit> {
    pick_with(scene, camera, show_rapids, at, size, tolerance, Moves::All)
}

/// [`pick`], testing only `moves` of the toolpaths.
pub fn pick_with(
    scene: &Scene,
    camera: &OrbitCamera,
    show_rapids: bool,
    at: Vec2,
    size: Vec2,
    tolerance: f32,
    moves: Moves<'_>,
) -> Option<Hit> {
    let view_projection = camera.view_projection(size);
    let screen = |p: Vec3| {
        let ndc = view_projection.project_point3(p);
        Vec2::new((ndc.x + 1.0) * 0.5 * size.x, (1.0 - ndc.y) * 0.5 * size.y)
    };
    // In perspective, what lies nearer than the near plane is not drawn: a line is cut there.
    let (near, _) = camera.near_far();
    let (perspective, eye, forward) = (camera.perspective(), camera.eye(), -camera.back());
    let depth = |p: Vec3| (p - eye).dot(forward);
    let in_front = |a: Vec3, b: Vec3| -> Option<(Vec3, Vec3)> {
        if !perspective {
            return Some((a, b));
        }
        let (da, db) = (depth(a), depth(b));
        match (da >= near, db >= near) {
            (true, true) => Some((a, b)),
            (false, false) => None,
            (true, false) => Some((a, a.lerp(b, (da - near) / (da - db)))),
            (false, true) => Some((b.lerp(a, (db - near) / (db - da)), b)),
        }
    };
    // How far along a line the point `t` of the way along its picture is: in perspective, nearer
    // parts take more of the picture.
    let along_line = |t: f32, a: Vec3, b: Vec3| {
        let (da, db) = (depth(a), depth(b));
        let whole = (1.0 - t) * db + t * da;
        match perspective && whole > 0.0 {
            true => t * da / whole,
            false => t,
        }
    };
    // The point of a line nearest the pointer on screen, in the scene (none behind the eye).
    let nearest = |a: Vec3, b: Vec3| {
        let (a, b) = in_front(a, b)?;
        let (sa, sb) = (screen(a), screen(b));
        let t = nearest_along(sa, sb, at);
        Some((at.distance(sa.lerp(sb, t)), a.lerp(b, along_line(t, a, b))))
    };
    let closest = |best: Option<(f32, Hit)>, (d, hit): (f32, Hit)| match best {
        Some((bd, _)) if bd <= d => best,
        _ => Some((d, hit)),
    };

    let overlay = scene
        .overlays
        .iter()
        .enumerate()
        .filter_map(|(i, s)| {
            let pick = s.pick?;
            let (d, point) = nearest(s.start, s.end)?;
            (d <= tolerance).then_some((
                d,
                Hit { pick: Some(pick), target: HitTarget::Overlay(i), point, face: None, edge: None },
            ))
        })
        .fold(None, closest);
    if let Some((_, hit)) = overlay {
        return Some(hit);
    }

    let mut best: Option<(f32, Hit)> = None;
    let mut test = |t: usize, i: usize| {
        let Some(path) = scene.toolpaths.get(t) else { return };
        if i >= path.len() || (!show_rapids && path.kind[i] == MoveKind::Rapid) {
            return;
        }
        let Some((a, b)) = path.ends(i) else { return };
        let Some((d, point)) = nearest(a, b) else { return };
        if d <= tolerance {
            let move_index = u32::try_from(i).unwrap_or(u32::MAX);
            let target = HitTarget::Move { toolpath: t, move_index };
            best = closest(best, (d, Hit { pick: path.pick, target, point, face: None, edge: None }));
        }
    };
    match moves {
        Moves::All => {
            for (t, path) in scene.toolpaths.iter().enumerate() {
                for i in 0..path.len() {
                    test(t, i);
                }
            }
        }
        // In order, so that of equally near moves the first wins, as with all of them.
        Moves::Only(pairs) => {
            for &(t, i) in pairs {
                test(t, i as usize);
            }
        }
    }
    if let Some((_, hit)) = best {
        return Some(hit);
    }

    // The nearest edge of `solid` on screen within the tolerance, nearer than `behind` (in
    // depth), with its line's end the pointer is at too.
    let edge_of = |solid: &Solid, behind: f32| -> Option<(f32, Vec3, EdgeHit)> {
        let mut found: Option<(f32, Vec3, &openspindle_mesh::MeshEdge)> = None;
        for line in solid.mesh.iter().flat_map(|mesh| &mesh.edges) {
            let points: Vec<Vec3> =
                line.points.iter().map(|p| solid.placement.transform_point3(Vec3::from(*p))).collect();
            for pair in points.windows(2) {
                let Some((d, point)) = nearest(pair[0], pair[1]) else { continue };
                if d <= tolerance && depth(point) <= behind && found.is_none_or(|(near, _, _)| d < near) {
                    found = Some((d, point, line));
                }
            }
        }
        found.map(|(d, point, line)| {
            let ends = [line.points.first(), line.points.last()];
            let end = ends.iter().position(|end| {
                end.is_some_and(|p| {
                    at.distance(screen(solid.placement.transform_point3(Vec3::from(*p)))) <= tolerance
                })
            });
            (d, point, EdgeHit { edge: line.edge, end })
        })
    };
    if let Some(surface) = pick_surface(scene, camera, at, size) {
        let solid = &scene.solids[surface.solid];
        // On the surface under the pointer, or in front of it.
        let edge = edge_of(solid, depth(surface.point) + EDGE_DEPTH).map(|(_, _, edge)| edge);
        return Some(Hit {
            pick: Some(surface.pick),
            target: HitTarget::Solid(surface.solid),
            point: surface.point,
            face: surface.face,
            edge,
        });
    }
    // Past every surface, an edge on a solid's outline (a corner, a rim seen edge on).
    scene
        .solids
        .iter()
        .enumerate()
        .filter_map(|(index, solid)| {
            let pick = solid.pick?;
            let (d, point, edge) = edge_of(solid, f32::INFINITY)?;
            Some((
                d,
                Hit {
                    pick: Some(pick),
                    target: HitTarget::Solid(index),
                    point,
                    face: None,
                    edge: Some(edge),
                },
            ))
        })
        .fold(None, closest)
        .map(|(_, hit)| hit)
}

/// Where the ray under a point of the view meets a solid with a pick id.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SurfaceHit {
    /// An index into `Scene::solids`.
    pub solid: usize,
    pub pick: PickId,
    /// The point of its surface, in the scene.
    pub point: Vec3,
    /// The face of its model's geometry there (`MeshData::faces`); None for a mesh without faces
    /// or a solid drawn as its box.
    pub face: Option<u32>,
}

/// The surface under `at` (points from the view's top left) in a view `size` points large: where
/// the ray first meets a solid with a pick id, its mesh's triangles, or its fallback box when it
/// has no mesh; in perspective, nothing nearer than the near plane, which is not drawn. A
/// see-through solid gives way to a `pick_through` one the ray meets behind it, past see-through
/// solids only (a part through the stock around it).
pub fn pick_surface(scene: &Scene, camera: &OrbitCamera, at: Vec2, size: Vec2) -> Option<SurfaceHit> {
    let ray = camera.ray(at, size);
    let from = match camera.perspective() {
        true => camera.near_far().0 / ray.dir.dot(-camera.back()).max(f32::EPSILON),
        false => 0.0,
    };
    // Nearest first by their bounds: none past the first that decides can come before it.
    let mut boxes: Vec<(f32, usize)> = scene
        .solids
        .iter()
        .enumerate()
        .filter(|(_, solid)| solid.pick.is_some())
        .filter_map(|(i, solid)| Some((entry(&ray, &solid.bounds(), from)?, i)))
        .collect();
    boxes.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut hits: Vec<(f32, usize, Option<u32>)> = Vec::new();
    // The nearest hit that is opaque or picked through: what decides.
    let mut decides: Option<f32> = None;
    for (near, i) in boxes {
        if decides.is_some_and(|t| near > t) {
            break;
        }
        let solid = &scene.solids[i];
        let Some((t, face)) = surface(&ray, solid, from) else { continue };
        if !see_through(solid) || solid.pick_through {
            decides = Some(decides.map_or(t, |d| d.min(t)));
        }
        hits.push((t, i, face));
    }
    hits.sort_by(|a, b| a.0.total_cmp(&b.0));
    let &first = hits.first()?;
    let through =
        hits.iter().find(|&&(_, i, _)| !see_through(&scene.solids[i]) || scene.solids[i].pick_through);
    let (t, i, face) = match through {
        Some(&hit) if see_through(&scene.solids[first.1]) && scene.solids[hit.1].pick_through => hit,
        _ => first,
    };
    let pick = scene.solids[i].pick?;
    Some(SurfaceHit { solid: i, pick, point: ray.at(t), face })
}

/// Whether it is drawn see-through.
fn see_through(solid: &Solid) -> bool {
    solid.finish.opacity < 1.0
}

/// How far along `ray` it first meets `solid`'s surface, not nearer than `from`, and the face of
/// its model's geometry there: its mesh's triangles in its own frame, else its fallback box there
/// (no face).
fn surface(ray: &Ray, solid: &Solid, from: f32) -> Option<(f32, Option<u32>)> {
    // Along the ray in the solid's frame, a distance is the same as in the scene's.
    let to_solid = solid.placement.inverse();
    let local =
        Ray { origin: to_solid.transform_point3(ray.origin), dir: to_solid.transform_vector3(ray.dir) };
    let Some(mesh) = &solid.mesh else { return entry(&local, &solid.fallback, from).map(|t| (t, None)) };
    let corner = |k: u32| mesh.positions.get(k as usize).map(|p| Vec3::from(*p));
    mesh.indices
        .as_chunks::<3>()
        .0
        .iter()
        .enumerate()
        .filter_map(|(index, [a, b, c])| {
            Some((triangle(&local, corner(*a)?, corner(*b)?, corner(*c)?)?, index))
        })
        .filter(|(t, _)| *t >= from)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(t, index)| (t, mesh.faces.get(index).copied()))
}

/// How far along `ray` it enters `bounds`, not nearer than `from`; None when it misses them.
fn entry(ray: &Ray, bounds: &Aabb, from: f32) -> Option<f32> {
    let inv = ray.dir.recip();
    let a = (bounds.min - ray.origin) * inv;
    let b = (bounds.max - ray.origin) * inv;
    // A zero direction component gives ±inf or NaN; min/max skip NaN.
    let near = a.min(b).max_element().max(from);
    let far = a.max(b).min_element();
    (near <= far).then_some(near)
}

/// How far along `ray` it meets the triangle a, b, c, from either side (Möller–Trumbore); None
/// when it misses it or meets it behind the ray's origin.
fn triangle(ray: &Ray, a: Vec3, b: Vec3, c: Vec3) -> Option<f32> {
    let (ab, ac) = (b - a, c - a);
    let p = ray.dir.cross(ac);
    let det = ab.dot(p);
    if det.abs() < 1e-12 {
        return None;
    }
    let inverse = 1.0 / det;
    let s = ray.origin - a;
    let u = s.dot(p) * inverse;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = s.cross(ab);
    let v = ray.dir.dot(q) * inverse;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = ac.dot(q) * inverse;
    (t > 0.0).then_some(t)
}
