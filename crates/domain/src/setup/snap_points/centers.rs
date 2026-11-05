//! Centres as snap points: of holes, slots and pins, of the stock's top, and of fixtures' tops.

use super::super::setup_items::{AssemblySubject, DrawnUse};
use crate::geometry::millimetres::EPSILON;
use crate::geometry::rotation::round_nm;
use crate::models::composition::{Assembly, Entity, GeometryRef};
use crate::models::geometry::{BoxFace, FeatureOfSize};
use crate::primitives::Point3;
use openspindle_nc::numbers::format_millimetres;

use super::*;

/// The holes (internal) or pins (external) of the bed's and the fixtures' bodies standing up, at
/// their rims, "Bed · Ø5 hole", but those something else stands over higher. Of those at one
/// place, the highest: a counterbore over its hole, one face of a cylinder its file splits.
pub(super) fn cylinder_targets(
    subject: &AssemblySubject<'_>,
    bodies: &[(&DrawnUse, Body<'_>)],
    stands: &[Stand],
    feature: FeatureOfSize,
) -> Vec<SnapPoint> {
    let resolved = &subject.resolved;
    let Some(table) = subject.table() else { return Vec::new() };
    let (kind, noun) = match feature {
        FeatureOfSize::Internal => (SnapPointKind::Hole, "hole"),
        FeatureOfSize::External => (SnapPointKind::Center, "pin"),
    };
    let setup = subject.assembly;
    let on_items = bodies.iter().filter(|(owner, _)| !is_stock(setup, owner));
    let mut targets: Vec<SnapPoint> = on_items
        .clone()
        .flat_map(|(item, body)| {
            body.rims(feature)
                .into_iter()
                .filter(|(_, _, rim)| !covered(stands, &body.node.node, *rim))
                .map(|(face, diameter, rim)| SnapPoint {
                    key: GeometryRef::new(&body.node.node, Entity::Face(face)).key(),
                    label: format!("{} · Ø{} {noun}", item.name, format_millimetres(diameter)),
                    kind,
                    position: rim,
                    corner: None,
                    owner: item.root.occurrence.clone(),
                })
                .collect::<Vec<_>>()
        })
        .collect();
    // The named points that are the centre of a feature of size (`Point::feature`): what a model
    // drawn by a mesh alone says of its holes and pins, on its item's top (a fixture's highest,
    // the bed's where its points are).
    targets.extend(on_items.flat_map(|(item, body)| {
        let top = match is_machine(setup, item) {
            false => resolved.bounds_in(&item.root, &table).ok().map(|bounds| bounds.max[2]),
            true => None,
        };
        body.node
            .points
            .iter()
            .filter(|held| held.point.feature == Some(feature))
            .filter_map(|held| {
                let point = GeometryRef::new(&body.node.node, Entity::point(&held.point.id));
                let [x, y, z] = resolved.point_in(&point, &table).ok()?.position;
                let position = [x, y, top.unwrap_or(z)].map(round_nm);
                (!covered(stands, &body.node.node, position)).then(|| SnapPoint {
                    key: point.key(),
                    label: format!("{} · {}", item.name, held.point.name),
                    kind,
                    position,
                    corner: None,
                    owner: item.root.occurrence.clone(),
                })
            })
            .collect::<Vec<_>>()
    }));
    let same_place = |a: Point3, b: Point3| (a[0] - b[0]).abs() <= EPSILON && (a[1] - b[1]).abs() <= EPSILON;
    targets
        .iter()
        .enumerate()
        .filter(|(index, target)| {
            !targets.iter().enumerate().any(|(other_index, other)| {
                let (z, other_z) = (target.position[2], other.position[2]);
                same_place(other.position, target.position)
                    && (other_z > z + EPSILON || (other_z >= z - EPSILON && other_index < *index))
            })
        })
        .map(|(_, target)| target.clone())
        .collect()
}

/// The stock's top centre (its box's `BoxFace::Top`), unless something stands over it higher.
pub(super) fn stock_center(
    subject: &AssemblySubject<'_>,
    bodies: &[(&DrawnUse, Body<'_>)],
    stands: &[Stand],
) -> Vec<SnapPoint> {
    let Ok(stock) = subject.resolved.stock() else { return Vec::new() };
    let Some((item, body)) = bodies.iter().find(|(_, body)| body.node.node == stock) else {
        return Vec::new();
    };
    let top = BoxFace::Top.entity();
    let Some((at, _)) = body.geometry.spot(&top) else { return Vec::new() };
    let position = body.at(at);
    if covered(stands, &stock, position) {
        return Vec::new();
    }
    vec![SnapPoint {
        key: GeometryRef::new(&stock, top).key(),
        label: format!("{} · top center", item.name),
        kind: SnapPointKind::Center,
        position,
        corner: None,
        owner: item.root.occurrence.clone(),
    }]
}

/// The centres of the fixtures' tops a probe can touch off on: the centroids of their walls'
/// top faces (`Geometry::top_faces`) at least `MIN_TOP` across in X and Y on the table, where
/// nothing else stands over them higher; an item's several numbered.
pub(super) fn fixture_top_centers(
    setup: &Assembly,
    bodies: &[(&DrawnUse, Body<'_>)],
    stands: &[Stand],
) -> Vec<SnapPoint> {
    // Grouped by occurrence, in the order the occurrences first come.
    let mut owners: Vec<(&DrawnUse, Vec<(GeometryRef, Point3)>)> = Vec::new();
    let walls = bodies.iter().filter(|(owner, body)| wall(setup, owner, body));
    for (item, body) in walls.filter(|(owner, _)| !is_stock(setup, owner)) {
        let geometry = body.geometry;
        let tops = geometry.top_faces(body.up).into_iter().filter_map(|face| {
            let corners: Vec<Point3> = geometry
                .face_vertices(face)
                .into_iter()
                .filter_map(|vertex| geometry.vertices.get(vertex as usize))
                .map(|point| body.at(*point))
                .collect();
            let across = |axis: usize| {
                let values = corners.iter().map(|corner| corner[axis]);
                values.clone().fold(f64::NEG_INFINITY, f64::max) - values.fold(f64::INFINITY, f64::min)
            };
            let position = body.at(geometry.faces.get(face as usize)?.centroid);
            let wide = across(0) >= MIN_TOP && across(1) >= MIN_TOP;
            (wide && !covered(stands, &body.node.node, position))
                .then(|| (GeometryRef::new(&body.node.node, Entity::Face(face)), position))
        });
        let tops: Vec<_> = tops.collect();
        match owners.iter_mut().find(|(owner, _)| owner.root == item.root) {
            Some((_, own)) => own.extend(tops),
            None => owners.push((item, tops)),
        }
    }
    owners
        .into_iter()
        .flat_map(|(owner, tops)| {
            let count = tops.len();
            tops.into_iter()
                .enumerate()
                .map(|(shown, (at, position))| {
                    let number = if count > 1 { format!(" {}", shown + 1) } else { String::new() };
                    SnapPoint {
                        key: at.key(),
                        label: format!("{} · top center{number}", owner.name),
                        kind: SnapPointKind::Center,
                        position,
                        corner: None,
                        owner: owner.root.occurrence.clone(),
                    }
                })
                .collect::<Vec<_>>()
        })
        .collect()
}
