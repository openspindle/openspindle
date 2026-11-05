//! Where a setup's models are solid on its machine's table: the boxes of the enabled
//! occurrences the tool may not cut (`Resolved::solids`), which a probe meets, and the top of the boards
//! it may cut (an MDF bed, a wasteboard), which carry the stock.

use super::setup::Setup;
use crate::geometry::rotation::round_nm;
use crate::models::composition::{Assembly, NodeRef, Resolved};
use crate::models::model::bounds_in;
use crate::primitives::Point3;

/// A box on the table that a probe meets, and the name of the occurrence it is part of.
#[derive(Debug, Clone, PartialEq)]
pub struct Solid {
    pub name: String,
    pub min: Point3,
    pub max: Point3,
}

/// Where a setup's unsuppressed occurrences the tool may not cut are solid on its table, but its machine, its
/// stock and its part: each node's boxes where it is.
pub fn wall_solids(plate: &Setup) -> Vec<Solid> {
    let resolved = plate.resolved();
    let Ok(table) = plate.table() else { return Vec::new() };
    resolved
        .solids()
        .into_iter()
        .filter(|solid| !solid.machinable)
        .filter(|solid| {
            let id = &solid.node.occurrence;
            *id != plate.assembly.machine.id
                && plate.assembly.stock.as_ref() != Some(id)
                && plate.assembly.part.as_ref() != Some(id)
        })
        .filter_map(|solid| {
            let frame = resolved.frame_in(&solid.node, &table).ok()?;
            let name = plate.assembly.find(&solid.node.occurrence)?.name.clone();
            Some(
                solid
                    .collision_boxes
                    .iter()
                    .map(|bounds| bounds_in(bounds, &frame))
                    .map(move |placed| Solid { name: name.clone(), min: placed.min, max: placed.max })
                    .collect::<Vec<_>>(),
            )
        })
        .flatten()
        .collect()
}

/// Whether a box stands under a point on the table: its footprint holds X and Y, edges included.
pub fn stands_under(solid: &Solid, point: &[f64]) -> bool {
    let (Some(&x), Some(&y)) = (point.first(), point.get(1)) else { return false };
    x >= solid.min[0] && x <= solid.max[0] && y >= solid.min[1] && y <= solid.max[1]
}

/// The top of the highest enabled board on the table (`table`) the tool may cut but the stock (an
/// MDF bed), which carries what stands on it; the table's top without one.
pub fn boards_top(setup: &Assembly, resolved: &Resolved, table: &NodeRef) -> f64 {
    setup
        .occurrences()
        .into_iter()
        .filter(|member| member.machinable && !member.suppressed && setup.stock.as_ref() != Some(&member.id))
        .filter_map(|member| resolved.bounds_in(&NodeRef::root(&member.id), table).ok())
        .map(|bounds| round_nm(bounds.max[2]))
        .fold(0.0, f64::max)
}
