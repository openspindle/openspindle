//! A setup's machine: the model its machine occurrence is of, a machine definition's machine model or the user's own
//! copy of it (`Model::definition`), which a device's anchor reads edit (`read_anchors`) when the setup is on it. Its Origin is
//! the machine's zero (MCS); its table's points are the anchors: the device's own
//! (`MachineDefinition::anchors`), then those its user added. The machine occurrence holds only what its
//! device's reads give it: its table's origin at the device's Anchor 1, and its table's top from a
//! tool's reading of the tool setter. What reads a setup's anchors or its setter
//! reading reads them here.

use openspindle_machine_contract::anchors::AnchorConfiguration;

use crate::geometry::rotation::{Frame3, round_nm};
use crate::machines::catalog::definition_of_assembly;
use crate::machines::definition::{MACHINE_USE, MachineDefinition};
use crate::models::composition::{
    Assembly, Entity, Model, ModelSource, Node, Occurrence, OccurrencePoint, OccurrenceSource, Point,
    PositionBasis, resolve,
};
use crate::setup::composition::AssemblyModels;
use openspindle_machine_contract::snapshot::ToolSetterReading;

/// A setup's occurrence of the machine `model`: the root of the setup, its Origin the machine's zero.
pub fn machine_use(model: &Model) -> Occurrence {
    Occurrence::new(MACHINE_USE, &model.name, OccurrenceSource::Model { id: model.id.clone() }, None)
}

/// The setup on the machine model `model`: its machine occurrence of it, named as it is, the table's
/// top a setter reading set kept where the model mounts its table.
pub fn on_machine_model(setup: &Assembly, model: &Model) -> Assembly {
    let mut next = setup.clone();
    let named = machine_use(model);
    next.machine.model = named.model;
    next.machine.name = named.name;
    with_table_top(&next, &AssemblyModels(std::slice::from_ref(model)))
}

/// The model a setup's machine occurrence is of, found among `models`; None for none.
pub fn machine_model<'a>(setup: &Assembly, models: &'a dyn ModelSource) -> Option<&'a Model> {
    let OccurrenceSource::Model { id } = &setup.machine.model else { return None };
    models.model(id)
}

/// The table of a setup's machine model; None on a machine no machine definition has, or a model without it.
fn table_node<'a>(
    kit: &MachineDefinition,
    setup: &Assembly,
    models: &'a dyn ModelSource,
) -> Option<&'a Node> {
    machine_model(setup, models)?.root.at(&kit.table)
}

/// The table's frame in the machine's coordinates: where the machine model mounts it, at its
/// device's Anchor 1 where a read of its anchors put it there, at the height a setter reading
/// put it at.
fn table_frame(kit: &MachineDefinition, setup: &Assembly, models: &dyn ModelSource) -> Frame3 {
    let mount = table_node(kit, setup, models).map_or(Frame3::IDENTITY, |node| node.transform);
    let Some(pose) = setup.machine.transform_overrides.get(&kit.table) else { return mount };
    let [x, y] = match has_anchors_read(kit, setup) {
        true => [pose.origin[0], pose.origin[1]],
        false => [mount.origin[0], mount.origin[1]],
    };
    mount.with_origin([x, y, pose.origin[2]])
}

/// Whether a read of its device's anchors placed the setup's table: its machine occurrence holds
/// the device's anchors as measured (`with_anchors_read`).
fn has_anchors_read(kit: &MachineDefinition, setup: &Assembly) -> bool {
    setup.machine.points.iter().any(|point| is_anchors_read(kit, point))
}

/// Whether `point` of a machine occurrence is one of its device's anchors on the table as a read
/// of them measured it.
fn is_anchors_read(kit: &MachineDefinition, point: &OccurrencePoint) -> bool {
    point.node == kit.table
        && kit.anchors.contains(&point.point.id.as_str())
        && matches!(point.position_basis, PositionBasis::Measured { .. })
}

/// The setup with a read of its device's anchors: its table's origin at the first, Anchor 1, at
/// the height a setter reading put it at, whatever machine model it is on, and each anchor read on
/// the table where the device stores it, in place of where its machine model has it. None for a
/// setup on another device, one on a machine no machine definition has, or one that has that read.
pub fn with_anchors_read(
    setup: &Assembly,
    device_id: &str,
    read: &AnchorConfiguration,
    models: &dyn ModelSource,
) -> Option<Assembly> {
    if setup.device_id.as_deref() != Some(device_id) {
        return None;
    }
    let kit = definition_of_assembly(setup, models)?;
    let first = read.anchors.first()?;
    let frame = table_frame(kit, setup, models);
    let mut next = setup.clone();
    let machine = &mut next.machine;
    let origin = [round_nm(first.x), round_nm(first.y), frame.origin[2]];
    let placed = frame.with_origin(origin);
    machine.transform_overrides.insert(kit.table.clone(), placed);
    machine.points.retain(|point| !is_anchors_read(kit, point));
    for anchor in read.anchors.iter().filter(|anchor| kit.anchors.contains(&anchor.id.as_str())) {
        let [x, y, _] = placed.local([anchor.x, anchor.y, origin[2]]);
        machine.points.push(OccurrencePoint {
            node: kit.table.clone(),
            point: Point::new(&anchor.id, &anchor.name, [round_nm(x), round_nm(y), 0.0]),
            position_basis: PositionBasis::Measured { measured_at: read.fetched_at },
        });
    }
    (next != *setup).then_some(next)
}

/// The setup with its table's pose (its top, which a setter reading set) where its machine model
/// mounts the table now, at the same height: after the model changed, such as by a read of the
/// device's anchors. As it is without such a pose.
pub fn with_table_top(setup: &Assembly, models: &dyn ModelSource) -> Assembly {
    let Some(kit) = definition_of_assembly(setup, models) else { return setup.clone() };
    let Some(pose) = setup.machine.transform_overrides.get(&kit.table) else { return setup.clone() };
    let frame = table_frame(kit, setup, models);
    if frame == *pose {
        return setup.clone();
    }
    let mut next = setup.clone();
    next.machine.transform_overrides.insert(kit.table.clone(), frame);
    next
}

/// The setup with a reading of its device's tool setter: its table's top as far below the
/// reading's machine Z as the setter's top is above the table (the model's point, which the
/// reading measures, at the time of the reading). None for a setup on another device, one on a
/// machine no machine definition has, or one that has it.
pub fn with_setter(
    setup: &Assembly,
    device_id: &str,
    read: &ToolSetterReading,
    models: &dyn ModelSource,
) -> Option<Assembly> {
    if setup.device_id.as_deref() != Some(device_id) {
        return None;
    }
    let kit = definition_of_assembly(setup, models)?;
    let (top, at) = kit.model_point(&kit.tool_setter)?;
    let top = top.clone();
    let frame = table_frame(kit, setup, models);
    let mut next = setup.clone();
    let machine = &mut next.machine;
    let z = round_nm(read.current_z - at[2]);
    machine
        .transform_overrides
        .insert(kit.table.clone(), frame.with_origin([frame.origin[0], frame.origin[1], z]));
    let setter = &kit.tool_setter.node;
    machine.points.retain(|point| point.node != *setter);
    machine.points.push(OccurrencePoint {
        node: setter.clone(),
        point: top,
        position_basis: PositionBasis::Measured { measured_at: read.read_at },
    });
    (next != *setup).then_some(next)
}

/// The machine Z at which the tool in its device's spindle met the tool setter, as the setup last
/// followed a reading of it (`with_setter`); None without one, or on a machine no machine definition has.
pub fn setter_z(setup: &Assembly, models: &dyn ModelSource) -> Option<f64> {
    let kit = definition_of_assembly(setup, models)?;
    let machine = &setup.machine;
    machine.points.iter().find(|point| point.node == kit.tool_setter.node)?;
    let z = machine.transform_overrides.get(&kit.table)?.origin[2];
    Some(round_nm(z + kit.trigger_height()?))
}

/// When the setup's setter reading was read (ms since the epoch); None without one, or on a
/// machine no machine definition has.
pub fn setter_read_at(setup: &Assembly, models: &dyn ModelSource) -> Option<f64> {
    let kit = definition_of_assembly(setup, models)?;
    let point = setup.machine.points.iter().find(|point| point.node == kit.tool_setter.node)?;
    match point.position_basis {
        PositionBasis::Measured { measured_at: at } => Some(at),
        _ => None,
    }
}

/// Whether a point of a machine definition's machine's table is an anchor: one of its device's own, or one its
/// user added; its tool change is none.
fn is_anchor(kit: &MachineDefinition, point: &Point) -> bool {
    !matches!(&kit.tool_change.entity, Entity::Point(id) if *id == point.id)
}

/// The anchors of a machine model of `kit`, points of its table on it: its device's own first, in
/// the machine definition's order, then those its user added.
pub fn model_anchors<'a>(kit: &MachineDefinition, model: &'a Model) -> Vec<&'a Point> {
    let Some(table) = model.root.at(&kit.table) else { return Vec::new() };
    let own = kit.anchors.iter().filter_map(|id| table.point(id));
    let added = table
        .points
        .iter()
        .filter(|point| is_anchor(kit, point) && !kit.anchors.contains(&point.id.as_str()));
    own.chain(added).collect()
}

/// A setup's anchors, points of its machine model's table, on it, each where a read of its device's
/// anchors put it (`with_anchors_read`) rather than where the model has it; none on a machine no
/// machine definition has.
pub fn setup_anchors(setup: &Assembly, models: &dyn ModelSource) -> Vec<Point> {
    let Some(kit) = definition_of_assembly(setup, models) else { return Vec::new() };
    let Some(model) = machine_model(setup, models) else { return Vec::new() };
    model_anchors(kit, model)
        .into_iter()
        .map(|anchor| setup.machine.point(&kit.table, &anchor.id).map_or(anchor, |read| &read.point).clone())
        .collect()
}

/// Whether an anchor of a setup is one its user added rather than one of its device's own; none is
/// on a machine no machine definition has.
pub fn is_added_anchor(setup: &Assembly, id: &str, models: &dyn ModelSource) -> bool {
    definition_of_assembly(setup, models).is_some_and(|kit| !kit.anchors.contains(&id))
}

/// Whether a setup's anchors were read from a device: a read of its device's anchors placed its
/// table (`with_anchors_read`), or its machine model is the user's own copy, which reads edit,
/// not its machine definition's, whose anchors are at the factory's places and which reads leave
/// as they are.
pub fn anchors_from_device(setup: &Assembly, models: &dyn ModelSource) -> bool {
    let Some(kit) = definition_of_assembly(setup, models) else { return false };
    has_anchors_read(kit, setup)
        || machine_model(setup, models).is_some_and(|model| model.id != kit.machine.id)
}

/// The setup's table's frame in the machine's coordinates, as its composition places it; None on
/// a machine no machine definition has, or where its composition does not place the table.
fn resolved_table(setup: &Assembly, models: &dyn ModelSource) -> Option<Frame3> {
    resolve(setup, models).frame(&definition_of_assembly(setup, models)?.table()).ok()
}

/// Machine X and Y of a point of the setup's table (X, Y and Z on it); None on a machine no machine definition
/// has.
pub fn table_to_machine(
    setup: &Assembly,
    models: &dyn ModelSource,
) -> Option<impl Fn([f64; 3]) -> [f64; 2] + use<>> {
    let frame = resolved_table(setup, models)?;
    Some(move |at| {
        let [x, y, _] = frame.apply(at);
        [round_nm(x), round_nm(y)]
    })
}

/// X and Y on the setup's table of a machine position (X and Y); as it is on a machine no machine definition has.
pub fn machine_to_table(setup: &Assembly, models: &dyn ModelSource) -> impl Fn([f64; 2]) -> [f64; 2] + use<> {
    let frame = resolved_table(setup, models).unwrap_or(Frame3::IDENTITY);
    move |[x, y]| {
        let [tx, ty, _] = frame.local([x, y, frame.origin[2]]);
        [round_nm(tx), round_nm(ty)]
    }
}

/// How far a machine model's bed sits from where its machine definition's machine model has it, X and Y.
pub fn bed_offset(kit: &MachineDefinition, model: &Model) -> [f64; 2] {
    match (model.root.at(&kit.bed), kit.machine.root.at(&kit.bed)) {
        (Some(held), Some(kit_bed)) => {
            [0, 1].map(|axis| round_nm(held.transform.origin[axis] - kit_bed.transform.origin[axis]))
        }
        _ => [0.0; 2],
    }
}

/// A machine model of `kit` with its bed `offset` (X and Y) from where its machine definition's machine model has
/// it.
pub fn with_bed_offset(kit: &MachineDefinition, model: &Model, offset: [f64; 2]) -> Model {
    let mut next = model.clone();
    if let (Some(bed), Some(kit_bed)) = (next.root.at_mut(&kit.bed), kit.machine.root.at(&kit.bed)) {
        bed.transform = kit_bed.transform.moved([offset[0], offset[1], 0.0]);
    }
    next
}

/// A machine model of `kit` with the anchors read from its device: its table at the first, and each
/// one a point of its table at its distance from the first, named as the device names it. Its
/// other points stay.
pub fn read_anchors(kit: &MachineDefinition, model: &Model, configuration: &AnchorConfiguration) -> Model {
    let mut next = model.clone();
    let Some(table) = next.root.at_mut(&kit.table) else { return next };
    let [x, y] = configuration
        .anchors
        .first()
        .map_or([table.transform.origin[0], table.transform.origin[1]], |first| [first.x, first.y]);
    table.transform = table.transform.with_origin([round_nm(x), round_nm(y), table.transform.origin[2]]);
    for anchor in &configuration.anchors {
        let at = [round_nm(anchor.x - x), round_nm(anchor.y - y), 0.0];
        match table.points.iter_mut().find(|point| point.id == anchor.id) {
            Some(point) => {
                point.name = anchor.name.clone();
                point.position = at;
            }
            None => table.points.push(Point::new(&anchor.id, &anchor.name, at)),
        }
    }
    next
}

/// The anchors a machine model of `kit` has that its user added (`model_anchors`), in order.
pub fn added_anchors<'a>(kit: &MachineDefinition, model: &'a Model) -> Vec<&'a Point> {
    model_anchors(kit, model).into_iter().filter(|point| !kit.anchors.contains(&point.id.as_str())).collect()
}
