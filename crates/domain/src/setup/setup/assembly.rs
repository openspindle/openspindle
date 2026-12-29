//! A setup's assembly made and changed: a new setup on its machine, its stock, part and work origin
//! uses, a stock set or taken away, and an occurrence taken out with what was placed on it left where it was.

use super::super::composition::{occurrence_node, table_of};
use super::super::machine::machine_use;
use crate::geometry::rotation::{Frame3, round_nm};
use crate::machines::catalog::definition_of_assembly;
use crate::machines::definition::MachineDefinition;
use crate::models::composition::{
    Assembly, Entity, GeometryRef, Model, ModelSource, NodeId, NodeRef, Occurrence, OccurrenceSource, OwnRef,
    PositionBasis, Relation, resolve,
};
use crate::models::geometry::box_vertex;

/// A box's top-front-left corner: a new stock's work origin.
pub const TOP_FRONT_LEFT: Entity = box_vertex([false, false, true]);

/// A box's bottom-front-left corner: what a stock is placed by at a point.
pub const MIN_CORNER: Entity = box_vertex([false; 3]);

/// The id a new setup's stock's occurrence has (`Setup::stock`).
pub(super) const STOCK_ID: &str = "stock";

/// The id a new setup's work origin's occurrence has (`Setup::wcs`).
pub(super) const WCS_ID: &str = "work-origin";

/// What a setup's stock occurrence is called until the user names it.
pub const STOCK_NAME: &str = "Stock";

/// The occurrence of the stock model `stock` (a project model, `Stock::model`), where `relation` puts
/// it: named Stock, the tool may cut it, and it is as sure as how it was put there.
pub fn stock_occurrence(stock: &Model, relation: Relation, certainty: PositionBasis) -> Occurrence {
    Occurrence {
        position_basis: certainty,
        machinable: true,
        ..Occurrence::new(
            STOCK_ID,
            STOCK_NAME,
            OccurrenceSource::Model { id: stock.id.clone() },
            Some(relation),
        )
    }
}

/// The id a part's occurrence has where it is added (`Setup::part`).
pub(super) const PART_ID: &str = "part";

/// A part's occurrence, named `name`, of `model`, where `relation` puts it.
pub fn part_occurrence(name: &str, model: OccurrenceSource, relation: Relation) -> Occurrence {
    Occurrence::new(PART_ID, name, model, Some(relation))
}

/// The work origin's occurrence, where `relation` puts it: nothing drawn.
pub fn wcs_occurrence(relation: Relation) -> Occurrence {
    Occurrence::new(WCS_ID, "Work Origin", OccurrenceSource::CoordinateSystem, Some(relation))
}

/// The work origin on `entity` of the stock's box body, the occurrence `stock`.
pub fn on_stock(stock: &NodeId, entity: Entity) -> Relation {
    Relation::Joint {
        to: GeometryRef::new(&NodeRef::root(stock), entity),
        origin: OwnRef::default(),
        offset: Frame3::IDENTITY,
    }
}

/// What a new setup starts with: its machine's machine definition and model (the machine definition's own, or the user's copy a
/// device's reads edit), its stock model (none for none), and the device it is for.
#[derive(Debug, Clone, PartialEq)]
pub struct AssemblyStart<'a> {
    pub definition: &'static MachineDefinition,
    /// Its machine model; None for its machine definition's.
    pub machine: Option<&'a Model>,
    pub stock: Option<&'a Model>,
    pub device_id: Option<String>,
}

/// Where a new setup without stock puts its work origin: on its machine's table's Origin.
fn on_table_origin(kit: &MachineDefinition) -> Relation {
    Relation::Joint {
        to: GeometryRef::new(&kit.table(), Entity::Origin),
        origin: OwnRef::default(),
        offset: Frame3::IDENTITY,
    }
}

/// A new setup: its machine, the stock where its machine definition puts a new one (`MachineDefinition::stock_place`),
/// laid there by hand (Uncertain), and the work origin on the stock's top front-left corner;
/// without stock, on the table's Origin.
pub fn new_assembly(start: AssemblyStart<'_>) -> Assembly {
    let kit = start.definition;
    let machine = machine_use(start.machine.unwrap_or(&kit.machine));
    let (stock_id, stock, origin) = match start.stock {
        Some(held) => {
            let member = stock_occurrence(held, kit.stock_place.clone(), PositionBasis::Estimated);
            let origin = on_stock(&member.id, TOP_FRONT_LEFT);
            let id = member.id.clone();
            (Some(id), Some(member), origin)
        }
        None => (None, None, on_table_origin(kit)),
    };
    let wcs = wcs_occurrence(origin);
    let wcs_id = wcs.id.clone();
    let uses = stock.into_iter().chain([wcs]).collect();
    Assembly {
        machine,
        occurrences: uses,
        wcs: Some(wcs_id),
        stock: stock_id,
        part: None,
        device_id: start.device_id,
    }
}

/// The setup with an occurrence of the stock model `stock` (none for none), placed where its machine definition puts a new
/// stock where it had none, the work origin then on its top front-left corner. Gone, a work
/// origin on it stays where it was, placed on the table's Origin. Where a stock was, the new one
/// stays, with its name, flags and points. A setup on a machine no machine definition has gets no stock, as it
/// has no place for one.
pub fn with_stock(setup: &Assembly, stock: Option<&Model>, models: &dyn ModelSource) -> Assembly {
    let held = setup.stock_occurrence().cloned();
    let id = held.as_ref().map_or_else(|| NodeId::new(STOCK_ID), |held| held.id.clone());
    let mut next = setup.clone();
    match (held, stock) {
        (None, None) => {}
        (Some(_), None) => {
            next = without_use(setup, &id, models);
        }
        (Some(held), Some(stock)) => {
            let kit = definition_of_assembly(setup, models);
            let Some(relation) = held.relation.clone().or_else(|| kit.map(|kit| kit.stock_place.clone()))
            else {
                return next;
            };
            let member =
                Occurrence { id: id.clone(), ..stock_occurrence(stock, relation, held.position_basis) };
            let member = Occurrence {
                name: held.name.clone(),
                grounded: held.grounded,
                suppressed: held.suppressed,
                points: held.points.clone(),
                joints: held.joints.clone(),
                ..member
            };
            if let Some(slot) = next.find_mut(&id) {
                *slot = member;
            }
        }
        (None, Some(stock)) => {
            let Some(kit) = definition_of_assembly(setup, models) else { return next };
            next.occurrences.push(stock_occurrence(stock, kit.stock_place.clone(), PositionBasis::Estimated));
            next.stock = Some(id.clone());
            // Onto the stock's corner only from where a new setup puts it: one placed on the
            // machine, such as on an anchor or the work offset, stays.
            if let Some(wcs) = setup.wcs.as_ref().and_then(|wcs| next.find_mut(wcs))
                && !wcs.grounded
                && wcs.relation.as_ref() == Some(&on_table_origin(kit))
            {
                wcs.relation = Some(on_stock(&id, TOP_FRONT_LEFT));
            }
        }
    }
    next
}

/// The size of a setup's stock as it resolves.
pub fn held_size(setup: &Assembly, models: &dyn ModelSource) -> Option<[f64; 3]> {
    let resolved = resolve(setup, models);
    let bounds = resolved.node(&resolved.stock().ok()?).ok()?.bounding_box?;
    Some([0, 1, 2].map(|axis| round_nm(bounds.max[axis] - bounds.min[axis])))
}

/// The setup without the occurrence `id`, and the roles that named it: what
/// was placed on it stays where it was, placed on the table's Origin; on a machine no machine definition has, as
/// it is.
pub fn without_use(setup: &Assembly, id: &NodeId, models: &dyn ModelSource) -> Assembly {
    let before = resolve(setup, models);
    let table = table_of(setup, models);
    let mut next = setup.clone();
    next.remove(id);
    let held: Vec<NodeId> = next.occurrences().into_iter().map(|member| member.id.clone()).collect();
    for role in [&mut next.wcs, &mut next.stock, &mut next.part] {
        if role.as_ref().is_some_and(|named| !held.contains(named)) {
            *role = None;
        }
    }
    let Ok(table) = table else { return next };
    let Ok(table_frame) = before.frame(&table) else { return next };
    let ids: Vec<NodeId> = next.occurrences().into_iter().map(|member| member.id.clone()).collect();
    for other in ids {
        let on_it = next
            .find(&other)
            .and_then(|member| member.relation.as_ref())
            .is_some_and(|relation| relation.references().iter().any(|point| point.occurrence == *id));
        if !on_it {
            continue;
        }
        let Ok(frame) = before.frame(&occurrence_node(other.as_str())) else { continue };
        let offset = table_frame.inverse().compose(&frame);
        let offset = offset.snapped().with_origin(offset.origin.map(round_nm));
        if let Some(member) = next.find_mut(&other) {
            member.relation = Some(Relation::Joint {
                to: GeometryRef::new(&table, Entity::Origin),
                origin: OwnRef::default(),
                offset,
            });
        }
    }
    next
}
