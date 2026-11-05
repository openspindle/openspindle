//! The edges of the tops of a setup's stock and fixtures.

use openspindle_machine_contract::Invalid;
use serde::{Deserialize, Serialize};

use super::setup_items::{AssemblySubject, drawn_uses};
use crate::geometry::vec3::{cross, dot, minus};
use crate::models::composition::{Entity, GeometryRef, NodeRef};
use crate::primitives::Point3;

/// Whether a reference is a valid edge of a body.
pub fn validate_edge(edge: &GeometryRef) -> Result<(), Invalid> {
    edge.validate()?;
    match edge.entity {
        Entity::Edge(_) => Ok(()),
        _ => Err(Invalid("An edge is an edge of a body.".to_owned())),
    }
}

/// An edge of an item's top on the bed, from `start` to `end`, and what it is called. It runs
/// counter-clockwise round its top seen from above, so its top face lies to its left.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ItemEdge {
    pub r#ref: GeometryRef,
    pub label: String,
    pub start: Point3,
    pub end: Point3,
}

/// Where an edge's middle lies from the middle of its item's top, on the bed: front is towards
/// Y min, right towards X max, along the axis it is furthest on.
fn side_of(middle: Point3, top_middle: Point3) -> &'static str {
    let [dx, dy] = [middle[0] - top_middle[0], middle[1] - top_middle[1]];
    match dx.abs() >= dy.abs() {
        true if dx >= 0.0 => "right",
        true => "left",
        false if dy >= 0.0 => "back",
        false => "front",
    }
}

/// The straight edges of the top of a node's body on the bed (`Geometry::top_edges`), oriented
/// with the top to their left, and named by `name` and their side of the top.
fn top_edges_of(setup: &AssemblySubject<'_>, node: &NodeRef, name: &str) -> Option<Vec<ItemEdge>> {
    let body = setup.resolved.node(node).ok()?.body.clone()?;
    let frame = setup.resolved.frame_in(node, &setup.table()?).ok()?;
    let up = frame.unturn([0.0, 0.0, 1.0]);
    let on_table = |vertex: u32| frame.apply(body.vertices[vertex as usize]);
    let faces = body.top_faces(up);
    let edges: Vec<(u32, Point3, Point3)> = body
        .top_edges(up)
        .into_iter()
        .map(|index| {
            let edge = &body.edges[index as usize];
            let [start, end] = edge.vertices.map(on_table);
            // The top face the edge bounds is to its left, seen from above.
            let top = edge.faces.iter().find(|face| faces.contains(face))?;
            let towards = minus(frame.apply(body.faces[*top as usize].centroid), start);
            let left = cross([0.0, 0.0, 1.0], minus(end, start));
            Some(match dot(towards, left) >= 0.0 {
                true => (index, start, end),
                false => (index, end, start),
            })
        })
        .collect::<Option<_>>()?;
    let ends = edges.iter().flat_map(|(_, start, end)| [*start, *end]);
    let [min, max] = [f64::min, f64::max].map(|pick| {
        ends.clone().fold([f64::NAN; 3], |acc, point| [0, 1, 2].map(|axis| pick(acc[axis], point[axis])))
    });
    let top_middle = [0, 1, 2].map(|axis| (min[axis] + max[axis]) / 2.0);
    let sides: Vec<&str> = edges
        .iter()
        .map(|(_, start, end)| side_of([0, 1, 2].map(|axis| (start[axis] + end[axis]) / 2.0), top_middle))
        .collect();
    let mut seen = std::collections::HashMap::<&str, usize>::new();
    Some(
        edges
            .iter()
            .zip(&sides)
            .map(|((index, start, end), side)| {
                let shared = sides.iter().filter(|other| *other == side).count();
                let label = match shared > 1 {
                    true => {
                        let number = seen.entry(side).and_modify(|n| *n += 1).or_insert(1);
                        format!("{name} · {side} {number}")
                    }
                    false => format!("{name} · {side}"),
                };
                ItemEdge {
                    r#ref: GeometryRef::new(node, Entity::Edge(*index)),
                    label,
                    start: *start,
                    end: *end,
                }
            })
            .collect(),
    )
}

/// The edges of the top of the stock and of each other unsuppressed occurrence on the bed that has a body
/// (`drawn_uses`, but the machine's): its node's, at its frame, so a turned fixture's edges are
/// where they are. Takes a setup (`&Setup`), or the viewer's copy of its setup.
pub fn item_edges<'a>(setup: impl Into<AssemblySubject<'a>>) -> Vec<ItemEdge> {
    let setup = setup.into();
    let stock = setup.assembly.stock.as_ref();
    let mut uses: Vec<_> = drawn_uses(&setup)
        .into_iter()
        .filter(|drawn| drawn.root.occurrence != setup.assembly.machine.id)
        .collect();
    // The stock's first.
    uses.sort_by_key(|drawn| stock != Some(&drawn.root.occurrence));
    uses.iter().filter_map(|drawn| top_edges_of(&setup, &drawn.root, &drawn.name)).flatten().collect()
}
