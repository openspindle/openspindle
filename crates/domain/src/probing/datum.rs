//! What a probing operation probes: a vertex, an edge or a face of the body of a node of its
//! setup's assembly (the stock, the part, a fixture or a part of one), named by its entity
//! (`GeometryRef`), so it stays the same feature when the node moves or changes size. The work
//! zero the routine finds is that feature; where it is on the table is read from the setup's
//! composition, in the table's coordinates (`Resolved::point_in`).

use std::sync::Arc;

use crate::geometry::rotation::{Frame3, round_nm};
use crate::models::composition::{Entity, GeometryRef, NodeId, NodeRef, Resolved};
use crate::models::geometry::{Geometry, box_edge, box_entity_name, box_vertex};
use crate::primitives::{Point3, capitalize};
use crate::probing::tasks::origin::params::{OriginStrategy, PROBE_3D_CORNERS, Probe3dCorner, corner_inward};

/// What an outside corner routine finds: a top corner, or the upright edge under it.
pub const CORNER_FEATURE: &str =
    "An outside corner probes a corner: pick a top corner or a vertical edge of the stock or part.";
pub const OTHER_CORNER: &str = "The probed corner is not the operation's corner.";

/// Whether a corner is at X's max (right) and at Y's max (back).
fn corner_max(corner: Probe3dCorner) -> [bool; 2] {
    let right = matches!(corner, Probe3dCorner::FrontRight | Probe3dCorner::BackRight);
    let back = matches!(corner, Probe3dCorner::BackLeft | Probe3dCorner::BackRight);
    [right, back]
}

fn corner_of(left: bool, front: bool) -> Probe3dCorner {
    match (front, left) {
        (true, true) => Probe3dCorner::FrontLeft,
        (true, false) => Probe3dCorner::FrontRight,
        (false, true) => Probe3dCorner::BackLeft,
        (false, false) => Probe3dCorner::BackRight,
    }
}

/// The top corner of the box of the stock, the occurrence `stock`, at `corner`: the stock is a plain box,
/// the bed's way round.
pub fn stock_corner(stock: &NodeId, corner: Probe3dCorner) -> GeometryRef {
    let [x, y] = corner_max(corner);
    GeometryRef::new(&NodeRef::root(stock), box_vertex([x, y, true]))
}

/// Whether a datum is of the stock, the occurrence `stock`.
pub fn on_stock(datum: &GeometryRef, stock: Option<&NodeId>) -> bool {
    stock.is_some_and(|stock| datum.node_ref() == NodeRef::root(stock))
}

/// The corner a box body's top vertex or upright edge is at, in the box's own terms; None for
/// any other entity.
pub fn box_corner(entity: &Entity) -> Option<Probe3dCorner> {
    PROBE_3D_CORNERS.into_iter().find(|corner| {
        let [x, y] = corner_max(*corner);
        *entity == box_vertex([x, y, true]) || *entity == box_edge(2, [x, y, false])
    })
}

/// Why a routine cannot find `datum`, from what its entity is alone; None when it may. An
/// outside corner finds a corner (a vertex: X, Y and Z) or an upright edge (X and Y, Z on the top
/// it meets); which of its body's is one, the setup says (`placed_datum_issue`).
pub fn datum_issue(routine: OriginStrategy, datum: &GeometryRef) -> Option<&'static str> {
    match routine {
        OriginStrategy::OutsideCorner => {
            let corner = matches!(datum.entity, Entity::Vertex(_) | Entity::Edge(_));
            (!corner).then_some(CORNER_FEATURE)
        }
        _ => None,
    }
}

/// A node's body and its frame on the table; None for a node the setup does not place or that has
/// no body.
fn body_on_table(resolved: &Resolved, table: &NodeRef, node: &NodeRef) -> Option<(Arc<Geometry>, Frame3)> {
    let body = resolved.node(node).ok()?.body.clone()?;
    Some((body, resolved.frame_in(node, table).ok()?))
}

/// The table's up in a node's frame.
fn table_up(frame: &Frame3) -> Point3 {
    frame.unturn([0.0, 0.0, 1.0])
}

/// The vertices or edges of `body` an outside corner routine finds, as `entity` is one or the
/// other: its outside corners, or its upright outside edges, facing `up`. None for another entity.
fn corner_features(body: &Geometry, up: Point3, entity: &Entity) -> Option<Vec<Entity>> {
    match entity {
        Entity::Vertex(_) => Some(body.outside_corners(up).into_iter().map(Entity::Vertex).collect()),
        Entity::Edge(_) => Some(body.upright_edges(up, true).into_iter().map(Entity::Edge).collect()),
        _ => None,
    }
}

/// Why a routine cannot find `datum` on the setup: `datum_issue`, then for an outside
/// corner, a vertex that is not an outside corner of its body or an edge that is not an upright
/// outside edge of it, the table's up. None when it can, or where its node is not on the setup.
pub fn placed_datum_issue(
    resolved: &Resolved,
    table: &NodeRef,
    routine: OriginStrategy,
    datum: &GeometryRef,
) -> Option<&'static str> {
    if let Some(issue) = datum_issue(routine, datum) {
        return Some(issue);
    }
    if routine != OriginStrategy::OutsideCorner {
        return None;
    }
    let (body, frame) = body_on_table(resolved, table, &datum.node_ref())?;
    let features = corner_features(&body, table_up(&frame), &datum.entity)?;
    (!features.contains(&datum.entity)).then_some(CORNER_FEATURE)
}

/// Where a datum is on the table: the point the routine sets as work offset, and for an edge
/// its two ends.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DatumPlace {
    pub at: Point3,
    pub edge: Option<[Point3; 2]>,
}

/// Where a datum is on the table now: a vertex where it is, an edge's upper end with both its
/// ends, anything else at its spot. None where its node is not on the setup or has no such
/// entity.
pub fn datum_on_table(resolved: &Resolved, table: &NodeRef, datum: &GeometryRef) -> Option<DatumPlace> {
    let Entity::Edge(index) = datum.entity else {
        return Some(DatumPlace {
            at: resolved.point_in(datum, table).map(|spot| spot.position).ok()?,
            edge: None,
        });
    };
    let (body, frame) = body_on_table(resolved, table, &datum.node_ref())?;
    let edge = body.edges.get(index as usize)?;
    let ends = edge.vertices.map(|vertex| body.vertices.get(vertex as usize).copied());
    let [Some(from), Some(to)] = ends else { return None };
    let ends = [from, to].map(|end| frame.apply(end).map(round_nm));
    let at = if ends[1][2] > ends[0][2] { ends[1] } else { ends[0] };
    Some(DatumPlace { at, edge: Some(ends) })
}

/// The corner a datum is, as seen on the table: where it lies from its node's box middle, as
/// seen from the front of the machine (right for a part turned on the bed too). None for a
/// datum that is no vertex or edge, or a node not on the setup.
pub fn datum_corner(resolved: &Resolved, table: &NodeRef, datum: &GeometryRef) -> Option<Probe3dCorner> {
    if !matches!(datum.entity, Entity::Vertex(_) | Entity::Edge(_)) {
        return None;
    }
    let node = resolved.node(&datum.node_ref()).ok()?;
    let bounds = node.bounding_box?;
    let frame = resolved.frame_in(&datum.node_ref(), table).ok()?;
    let middle = frame.apply([0, 1, 2].map(|axis| (bounds.min[axis] + bounds.max[axis]) / 2.0)).map(round_nm);
    let at = datum_on_table(resolved, table, datum)?.at;
    Some(corner_of(at[0] < middle[0], at[1] < middle[1]))
}

/// The same kind of feature (a corner or an upright edge) of the same node at `corner` as seen on
/// the table: of its body's outside corners, or upright outside edges, those at that corner, the
/// one furthest toward it. Unchanged where there is none, or its node is not on the setup.
pub fn datum_at_corner(
    resolved: &Resolved,
    table: &NodeRef,
    datum: &GeometryRef,
    corner: Probe3dCorner,
) -> GeometryRef {
    let node = datum.node_ref();
    let Some((body, frame)) = body_on_table(resolved, table, &node) else { return datum.clone() };
    let Some(features) = corner_features(&body, table_up(&frame), &datum.entity) else {
        return datum.clone();
    };
    let [in_x, in_y] = corner_inward(corner);
    let outward = |at: Point3| -(in_x * at[0] + in_y * at[1]);
    features
        .into_iter()
        .map(|entity| GeometryRef::new(&node, entity))
        .filter(|moved| datum_corner(resolved, table, moved) == Some(corner))
        .filter_map(|moved| Some((outward(datum_on_table(resolved, table, &moved)?.at), moved)))
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .map_or_else(|| datum.clone(), |(_, moved)| moved)
}

/// A feature a routine can probe on the setup, as a pick or a choice offers it.
#[derive(Debug, Clone, PartialEq)]
pub struct DatumChoice {
    pub datum: GeometryRef,
    /// "Stock · front-left corner".
    pub label: String,
    pub place: DatumPlace,
}

/// The features a routine can probe on the setup: for an outside corner, the outside corners and
/// then the upright outside edges of the stock's and of the part's body, as the setup places them
/// (on a box body, its four top corners and four upright edges), each in corner order. None for
/// other routines.
pub fn datum_choices(resolved: &Resolved, table: &NodeRef, routine: OriginStrategy) -> Vec<DatumChoice> {
    if routine != OriginStrategy::OutsideCorner {
        return Vec::new();
    }
    let mut choices = Vec::new();
    for node in [resolved.stock().ok(), resolved.part()].into_iter().flatten() {
        let Some((body, frame)) = body_on_table(resolved, table, &node) else { continue };
        let up = table_up(&frame);
        for kind in [Entity::Vertex(0), Entity::Edge(0)] {
            let mut found: Vec<(usize, DatumChoice)> = Vec::new();
            for entity in corner_features(&body, up, &kind).unwrap_or_default() {
                let datum = GeometryRef::new(&node, entity);
                let Some(place) = datum_on_table(resolved, table, &datum) else { continue };
                let corner = datum_corner(resolved, table, &datum);
                let order = corner.and_then(|corner| PROBE_3D_CORNERS.iter().position(|own| *own == corner));
                found.push((
                    order.unwrap_or(PROBE_3D_CORNERS.len()),
                    DatumChoice { label: datum_label(resolved, Some(table), &datum, corner), datum, place },
                ));
            }
            found.sort_by_key(|(order, _)| *order);
            choices.extend(found.into_iter().map(|(_, choice)| choice));
        }
    }
    choices
}

/// A node's name in a label: the stock's and the part's by what they are, the rest by their own.
fn node_label(resolved: &Resolved, node: &NodeRef) -> String {
    if resolved.stock().ok().as_ref() == Some(node) {
        return "Stock".to_owned();
    }
    if resolved.part().as_ref() == Some(node) {
        return "Part".to_owned();
    }
    match resolved.node(node) {
        Ok(found) => found.name.clone(),
        Err(_) => capitalize(node.occurrence.as_str()),
    }
}

/// Whether a datum is of the setup's stock.
fn of_stock(resolved: &Resolved, datum: &GeometryRef) -> bool {
    resolved.stock().is_ok_and(|stock| datum.node_ref() == stock)
}

/// Whether a node's body is the box body of its box (it has no exact geometry), whose entities are
/// named by where they are on it (`box_entity_name`).
fn box_bodied(resolved: &Resolved, datum: &GeometryRef) -> bool {
    of_stock(resolved, datum)
        || resolved.node(&datum.node_ref()).is_ok_and(|node| {
            node.body.is_some() && node.mesh.as_ref().is_none_or(|mesh| mesh.geometry.is_none())
        })
}

/// What a datum is called: "Stock · Front Left Corner", "Part · Back Right Edge", "Stock ·
/// Top Face", "Part · Face 4"; `corner` is where it is on the table (else where it is now on the
/// table, `table`, or on the stock's box).
pub fn datum_label(
    resolved: &Resolved,
    table: Option<&NodeRef>,
    datum: &GeometryRef,
    corner: Option<Probe3dCorner>,
) -> String {
    let node = node_label(resolved, &datum.node_ref());
    let corner = corner
        .or_else(|| table.and_then(|table| datum_corner(resolved, table, datum)))
        .or_else(|| of_stock(resolved, datum).then(|| box_corner(&datum.entity)).flatten())
        .map(|corner| corner.label());
    let name = match box_bodied(resolved, datum) {
        true => box_entity_name(&datum.entity),
        false => None,
    }
    .unwrap_or_else(|| datum.entity.to_string());
    match (&datum.entity, corner) {
        (Entity::Vertex(_), Some(corner)) => format!("{node} · {corner} Corner"),
        (Entity::Edge(_), Some(corner)) => format!("{node} · {corner} Edge"),
        (Entity::Face(_), _) if box_bodied(resolved, datum) => format!("{node} · {name} Face"),
        _ => format!("{node} · {name}"),
    }
}
