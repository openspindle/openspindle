//! The bodies of a setup's nodes on the table, and what stands on it: each occurrence's bodies, whether
//! one is the stock, the machine or a wall, and whether a point of one is covered.

use super::super::setup_items::{AssemblySubject, DrawnUse};
use crate::geometry::millimetres::EPSILON;
use crate::geometry::rotation::{Frame3, round_nm};
use crate::geometry::vec3::plus;
use crate::models::composition::{Assembly, NodeId, NodePath, NodeRef, Resolved, ResolvedNode};
use crate::models::geometry::{FeatureOfSize, Geometry, Surface};
use crate::models::model::bounds_in;
use crate::primitives::Point3;
use crate::probing::tasks::origin::params::Probe3dCorner;
use std::collections::HashSet;

use super::*;

/// The body of an enabled node that draws, where it is on the table.
pub(super) struct Body<'p> {
    pub node: &'p ResolvedNode,
    pub geometry: &'p Geometry,
    /// Its node's frame in the table's coordinates.
    pub frame: Frame3,
    /// The table's up in its node's frame.
    pub up: Point3,
}

/// The bodies of the enabled nodes that draw something, in the order the setup resolves them, on
/// the table (`table`).
pub(super) fn bodies<'r>(resolved: &'r Resolved, table: &NodeRef) -> Vec<Body<'r>> {
    resolved
        .nodes()
        .iter()
        .filter(|node| !node.suppressed && node.mesh.is_some())
        .filter_map(|node| {
            let frame = resolved.frame_in(&node.node, table).ok()?;
            Some(Body { node, geometry: node.body.as_deref()?, up: frame.unturn([0.0, 0.0, 1.0]), frame })
        })
        .collect()
}

impl Body<'_> {
    /// A point of its frame on the table, to the nanometre.
    pub(super) fn at(&self, point: Point3) -> Point3 {
        self.frame.apply(point).map(round_nm)
    }

    /// Its cylinders standing up of `feature` (holes, or pins), each face with its diameter and
    /// its rim on the table (`Geometry::rim`: a hole's rim, a pin's top).
    pub(super) fn rims(&self, feature: FeatureOfSize) -> Vec<(u32, f64, Point3)> {
        self.geometry
            .upright_cylinders(self.up, feature)
            .into_iter()
            .filter_map(|face| {
                let Surface::CylindricalSurface { radius, .. } =
                    self.geometry.faces.get(face as usize)?.surface
                else {
                    return None;
                };
                Some((face, 2.0 * radius, self.at(self.geometry.rim(face, self.up)?)))
            })
            .collect()
    }

    /// The corner whose stock (outside, `sign` −1) or pocket (inside, `sign` 1) lies towards
    /// `sign` times the sum of the outward normals of the two planes `faces` on the table; None
    /// where that is not into one of the four quadrants.
    pub(super) fn corner(&self, faces: &[u32], sign: f64) -> Option<Probe3dCorner> {
        let &[first, second] = faces else { return None };
        let normals = (self.geometry.plane_normal(first)?, self.geometry.plane_normal(second)?);
        let [x, y, _] = self.frame.turn(plus(normals.0, normals.1));
        let side = |value: f64| (value.abs() > EPSILON).then(|| sign * value.signum());
        corner_toward([side(x)?, side(y)?])
    }
}

/// A box an occurrence is solid in, where it stands on the bed.
pub(in crate::setup) struct Stand {
    pub node: NodeRef,
    pub min: Point3,
    pub max: Point3,
}

/// The boxes the unsuppressed occurrences are solid in on the bed (the table, `table`): the solids of their
/// lowest nodes (`Resolved::solids`; a node with nodes below it is solid in them).
pub(in crate::setup) fn stands(resolved: &Resolved, table: &NodeRef) -> Vec<Stand> {
    let parents: HashSet<(NodeId, NodePath)> = resolved
        .nodes()
        .iter()
        .filter_map(|node| Some((node.node.occurrence.clone(), node.node.node.parent()?)))
        .collect();
    resolved
        .solids()
        .into_iter()
        .filter(|solid| !parents.contains(&(solid.node.occurrence.clone(), solid.node.node.clone())))
        .filter_map(|solid| Some((resolved.frame_in(&solid.node, table).ok()?, solid)))
        .flat_map(|(frame, solid)| {
            let boxes = solid.collision_boxes.iter().map(|bounds| bounds_in(bounds, &frame));
            boxes
                .map(|bounds| Stand { node: solid.node.clone(), min: bounds.min, max: bounds.max })
                .collect::<Vec<_>>()
        })
        .collect()
}

/// Whether something other than the node `node` stands over a point higher: a box (`stands`, but
/// the machine's, which carries the setup) whose footprint holds it, edges included, and whose
/// top is above it.
pub(super) fn covered(stands: &[Stand], node: &NodeRef, [x, y, z]: Point3) -> bool {
    stands.iter().any(|stand| {
        stand.node != *node
            && stand.max[2] > z + EPSILON
            && x >= stand.min[0] - EPSILON
            && x <= stand.max[0] + EPSILON
            && y >= stand.min[1] - EPSILON
            && y <= stand.max[1] + EPSILON
    })
}

/// The setup's bodies with the occurrence each is of: an occurrence's are its nodes at and below its root
/// (`DrawnUse::root`).
pub(super) fn use_bodies<'a, 'p>(
    subject: &'p AssemblySubject<'_>,
    uses: &'a [DrawnUse],
) -> Vec<(&'a DrawnUse, Body<'p>)> {
    let Some(table) = subject.table() else { return Vec::new() };
    bodies(&subject.resolved, &table)
        .into_iter()
        .filter_map(|body| {
            let node = &body.node.node;
            let owner = uses.iter().find(|drawn| {
                drawn.root.occurrence == node.occurrence && node.node.starts_with(&drawn.root.node)
            })?;
            Some((owner, body))
        })
        .collect()
}

/// Whether an occurrence is the setup's stock.
pub(super) fn is_stock(setup: &Assembly, owner: &DrawnUse) -> bool {
    setup.stock.as_ref() == Some(&owner.root.occurrence)
}

/// Whether an occurrence is the setup's machine.
pub(super) fn is_machine(setup: &Assembly, owner: &DrawnUse) -> bool {
    setup.machine.id == owner.root.occurrence
}

/// Whether a probe finds corners on an occurrence's body: the stock's, and another's the tool may not
/// cut but the machine's. A board it may cut (an MDF bed, a wasteboard) carries the stock and is
/// no wall.
pub(super) fn wall(setup: &Assembly, owner: &DrawnUse, body: &Body<'_>) -> bool {
    is_stock(setup, owner) || (!is_machine(setup, owner) && !body.node.machinable)
}
