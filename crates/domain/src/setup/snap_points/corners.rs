//! Outside corners of tops and inside corners where two walls meet, as snap points.

use super::super::setup_items::DrawnUse;
use crate::geometry::frame::Vec2;
use crate::geometry::vec3::dot;
use crate::models::composition::{Assembly, Entity, GeometryRef};
use crate::primitives::Point3;
use crate::probing::tasks::origin::params::{
    PROBE_3D_CORNER_LABELS, PROBE_3D_CORNERS, Probe3dCorner, corner_inward,
};
use std::collections::HashMap;

use super::*;

/// The corner whose stock (outside) or pocket (inside) lies towards `toward` (`corner_inward`).
pub(super) fn corner_toward([sx, sy]: Vec2) -> Option<Probe3dCorner> {
    PROBE_3D_CORNERS.into_iter().find(|&each| {
        let [x, y] = corner_inward(each);
        x == sx && y == sy
    })
}

/// A corner of a wall's body: an outside corner of its top (a vertex), or the upper end of an
/// inside corner (an upright edge).
pub(super) struct Corner<'a> {
    kind: SnapPointKind,
    corner: Probe3dCorner,
    position: Point3,
    owner: &'a DrawnUse,
    at: GeometryRef,
}

pub(super) fn corner_name(corner: Probe3dCorner) -> String {
    PROBE_3D_CORNER_LABELS
        .iter()
        .find(|(each, _)| *each == corner)
        .map_or(corner.label(), |(_, label)| label)
        .to_lowercase()
}

/// The outside corners of the walls' bodies (`Geometry::outside_corners`), on their tops: each
/// the corner whose stock lies opposite the outward normals of its two side planes (the planes
/// at it but the one facing up). One something else stands over higher is none.
pub(super) fn outside_corners<'a>(
    setup: &Assembly,
    bodies: &[(&'a DrawnUse, Body<'_>)],
    stands: &[Stand],
) -> Vec<Corner<'a>> {
    let mut corners = Vec::new();
    for (owner, body) in bodies.iter().filter(|(owner, body)| wall(setup, owner, body)) {
        let geometry = body.geometry;
        let vertices = geometry.outside_corners(body.up);
        let mut planes: HashMap<u32, Vec<u32>> =
            vertices.iter().map(|vertex| (*vertex, Vec::new())).collect();
        for edge in &geometry.edges {
            let [from, to] = edge.vertices;
            for vertex in if from == to { vec![from] } else { vec![from, to] } {
                if let Some(faces) = planes.get_mut(&vertex) {
                    faces.extend(edge.faces.iter().copied());
                }
            }
        }
        for vertex in vertices {
            let Some(mut faces) = planes.remove(&vertex) else { continue };
            faces.sort_unstable();
            faces.dedup();
            // The plane facing up is the one most along it; the other two are its sides.
            let facing =
                |face: &u32| geometry.plane_normal(*face).map_or(f64::NEG_INFINITY, |n| dot(n, body.up));
            let Some(top) = faces.iter().copied().max_by(|a, b| facing(a).total_cmp(&facing(b))) else {
                continue;
            };
            faces.retain(|face| *face != top);
            let Some(corner) = body.corner(&faces, -1.0) else { continue };
            let Some(&point) = geometry.vertices.get(vertex as usize) else { continue };
            let position = body.at(point);
            if covered(stands, &body.node.node, position) {
                continue;
            }
            corners.push(Corner {
                kind: SnapPointKind::OutsideCorner,
                corner,
                position,
                owner,
                at: GeometryRef::new(&body.node.node, Entity::Vertex(vertex)),
            });
        }
    }
    corners
}

/// The inside corners of the walls' bodies (`Geometry::upright_edges`, not convex), at their
/// upper ends: each the corner whose pocket lies along the outward normals of its two planes.
/// One something else stands over higher is none.
pub(super) fn inside_corners<'a>(
    setup: &Assembly,
    bodies: &[(&'a DrawnUse, Body<'_>)],
    stands: &[Stand],
) -> Vec<Corner<'a>> {
    let mut corners = Vec::new();
    for (owner, body) in bodies.iter().filter(|(owner, body)| wall(setup, owner, body)) {
        let geometry = body.geometry;
        for index in geometry.upright_edges(body.up, false) {
            let Some(edge) = geometry.edges.get(index as usize) else { continue };
            let Some(corner) = body.corner(&edge.faces, 1.0) else { continue };
            let ends = edge.vertices.iter().filter_map(|vertex| geometry.vertices.get(*vertex as usize));
            let Some(position) = ends.map(|point| body.at(*point)).max_by(|a, b| a[2].total_cmp(&b[2]))
            else {
                continue;
            };
            if covered(stands, &body.node.node, position) {
                continue;
            }
            corners.push(Corner {
                kind: SnapPointKind::InsideCorner,
                corner,
                position,
                owner,
                at: GeometryRef::new(&body.node.node, Entity::Edge(index)),
            });
        }
    }
    corners
}

/// Corners as targets: "Stock · back-right corner"; an item's one inside corner as
/// "L-bracket · inner corner", its several by their corners.
pub(super) fn corner_targets(corners: &[Corner<'_>]) -> Vec<SnapPoint> {
    let own_inner = |owner: &DrawnUse| {
        corners
            .iter()
            .filter(|each| each.kind == SnapPointKind::InsideCorner && each.owner.root == owner.root)
            .count()
    };
    corners
        .iter()
        .map(|Corner { kind, corner, position, owner, at }| {
            let name = corner_name(*corner);
            let what = match kind {
                SnapPointKind::InsideCorner if own_inner(owner) > 1 => format!("{name} inner corner"),
                SnapPointKind::InsideCorner => "inner corner".to_owned(),
                _ => format!("{name} corner"),
            };
            SnapPoint {
                key: at.key(),
                label: format!("{} · {what}", owner.name),
                kind: *kind,
                position: *position,
                corner: Some(*corner),
                owner: owner.root.occurrence.clone(),
            }
        })
        .collect()
}
