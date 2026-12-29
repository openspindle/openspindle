//! Where a setup's work origin is, on the table and on the machine, and what Run needs of it
//! Where it is on the machine is read from the setup's assembly: the work
//! origin's frame in the machine's coordinates (MCS), through the table the machine occurrence places
//! at Anchor 1 (`Setup::table`).

use std::sync::Arc;

use super::composition::work_origin;
use super::machine::{anchors_from_device, setup_anchors};
use super::setup::Setup;
use super::uses::moved;
use crate::geometry::rotation::{Frame3, round_nm};
use crate::machines::catalog::definition_of_assembly;
use crate::models::composition::{
    Assembly, Entity, GeometryRef, ModelSource, NodeRef, OwnRef, Point, PositionBasis, Problem, Relation,
};
use crate::models::geometry::BoxFace;
use crate::operations::operation::{OperationSource, ProbingSource};
use crate::primitives::Point3;
use crate::workspace::workspace::WorkspaceState;

/// What a setup's assembly answers, or None with the problem that keeps it from placing the
/// work origin logged: the setup is then left as it is.
fn answer<T>(result: Result<T, Problem>) -> Option<T> {
    result.inspect_err(|problem| log::warn!("work origin: {problem}")).ok()
}

/// Whether a setup sets its work Z by touching off the stock top (a touch-off).
pub fn touches_off_work_z(plate: &Setup) -> bool {
    plate.operations.iter().any(|operation| {
        matches!(operation.source, OperationSource::Probing(ProbingSource::SingleSurface(_)))
    })
}

/// A setup that touches off machines from work Z0 on the stock top, which the touch sets: its
/// work origin's Z stays there, whatever moved the stock or the origin (its relation moved to
/// it). Setups without stock, or without a touch-off, keep theirs; None where the setup stays as
/// it is.
pub fn touched_work_origin(plate: &Setup) -> Option<Setup> {
    let stock = plate.stock()?;
    if !touches_off_work_z(plate) {
        return None;
    }
    let (resolved, table) = (plate.resolved(), answer(plate.table())?);
    let stock_top = GeometryRef::new(&NodeRef::root(&stock.id), BoxFace::Top.entity());
    let top = answer(resolved.point_in(&stock_top, &table))?.position[2];
    let [_, _, z] = answer(work_origin(&resolved, &table))?;
    if (z - top).abs() < 1e-6 {
        return None;
    }
    let id = plate.assembly.wcs.clone()?;
    let relation = moved(&plate.assembly, &id, [0.0, 0.0, top - z], &plate.source()).ok()?;
    let mut next = plate.clone();
    next.assembly.find_mut(&id)?.relation = Some(relation);
    Some(next)
}

/// The setup with the work origin its touch-off sets (`touched_work_origin`).
pub fn with_touched_work_origin(plate: &Setup) -> Setup {
    touched_work_origin(plate).unwrap_or_else(|| plate.clone())
}

/// Where a setup has its work origin on the machine, X and Y, mm.
#[derive(Debug, Clone, PartialEq)]
pub struct WorkOffset {
    pub position: [f64; 2],
    /// Whether the anchor is the machine's factory default rather than read from it.
    pub factory: bool,
}

/// Whether a setup's anchors were read from the device it is set up for.
pub(crate) fn read_from_device(plate: &Setup) -> bool {
    anchors_from_device(&plate.assembly, &plate.source())
}

/// The points of the machine's table a setup's work origin is kept relative to: those the occurrence it
/// is placed on, or the one that is placed on, down their relations, is placed by on the table.
/// Each relation on the way names one occurrence; none where one names several, or the work origin
/// reaches the machine elsewhere.
fn kept_from(setup: &Assembly, models: &dyn ModelSource) -> Vec<String> {
    let Some(table) = definition_of_assembly(setup, models).map(|kit| kit.table()) else { return Vec::new() };
    let Some(mut at) = setup.wcs.clone() else { return Vec::new() };
    for _ in 0..setup.occurrences().len() {
        let Some(relation) = setup.find(&at).and_then(|member| member.relation.as_ref()) else { break };
        let references = relation.references();
        let Some(first) = references.first() else { break };
        if references.iter().any(|reference| reference.occurrence != first.occurrence) {
            break;
        }
        if first.occurrence == setup.machine.id {
            return references
                .iter()
                .filter(|reference| reference.node_ref() == table)
                .filter_map(|reference| match &reference.entity {
                    Entity::Point(id) => Some(id.clone()),
                    _ => None,
                })
                .collect();
        }
        at = first.occurrence.clone();
    }
    Vec::new()
}

/// The anchor a work origin is placed from on the machine: the one anchor it is kept relative to,
/// or for anything else on the machine the anchor with the table's origin's role
/// (`MachineDefinition::origin_anchor`), once the anchors are read from the setup's device. None
/// where that one was not read, and elsewhere on factory anchors: its work X and Y are set on the
/// Machine page.
fn machine_anchor(plate: &Setup) -> Option<Point> {
    let models = plate.source();
    let anchors = setup_anchors(&plate.assembly, &models);
    let kept = kept_from(&plate.assembly, &models);
    let mut held = anchors.iter().filter(|anchor| kept.contains(&anchor.id));
    match (held.next(), held.next()) {
        (Some(anchor), None) => Some(anchor.clone()),
        _ if read_from_device(plate) => {
            let origin = definition_of_assembly(&plate.assembly, &models)?.origin_anchor()?;
            anchors.into_iter().find(|anchor| anchor.id == origin)
        }
        _ => None,
    }
}

/// Where a setup has its work origin on the machine: its frame's origin in machine coordinates,
/// read from the setup's assembly. A program never sets it: Run cuts from the work offset the
/// machine has. None where its anchors were not read from the setup's device and it is not kept
/// from one.
pub fn work_origin_on_machine(plate: &Setup) -> Option<WorkOffset> {
    machine_anchor(plate)?;
    let resolved = plate.resolved();
    let wcs = answer(resolved.wcs())?;
    let [x, y, _] = answer(resolved.frame(&wcs))?.origin;
    Some(WorkOffset { position: [round_nm(x), round_nm(y)], factory: !read_from_device(plate) })
}

/// The work origin that puts a setup's work X and Y at machine X and Y `machine`, where the
/// machine keeps its work offset: the inverse of `work_origin_on_machine`, keeping Z. None unless
/// the setup's anchors were read from its device: only those place machine X and Y on the table.
pub fn work_origin_from_machine(plate: &Setup, [mx, my]: [f64; 2]) -> Option<Point3> {
    if !read_from_device(plate) {
        return None;
    }
    let (resolved, table) = (plate.resolved(), answer(plate.table())?);
    let [x, y, _] = answer(resolved.frame(&table))?.local([mx, my, 0.0]);
    let [_, _, z] = answer(work_origin(&resolved, &table))?;
    Some([round_nm(x), round_nm(y), z])
}

/// A setup as the machine has it: its work origin at machine X and Y `machine`, where the machine
/// keeps its work offset, kept from the table's origin, its height and axes as they are. What a
/// connected machine's setups are shown and checked as (`with_machine_work_offset`); it is never
/// saved. None where the setup's anchors were not read from its device: only those place machine
/// X and Y on the table.
fn on_machine_work_offset(plate: &Setup, machine: [f64; 2]) -> Option<Setup> {
    let point = definition_of_assembly(&plate.assembly, &plate.source())?.origin_anchor()?;
    let [x, y, _] = work_origin_from_machine(plate, machine)?;
    on_table_point(plate.clone(), point, Some([x, y]), PositionBasis::Nominal)
}

/// The workspace as device `device_id` has it, whose work offset is at machine X and Y `machine`:
/// each of its setups with its work origin there (`on_machine_work_offset`), the others as they
/// are.
pub fn with_machine_work_offset(
    state: &WorkspaceState,
    device_id: &str,
    machine: [f64; 2],
) -> WorkspaceState {
    let on_machine = |plate: &Arc<Setup>| {
        let held = plate.assembly.device_id.as_deref() == Some(device_id);
        held.then(|| on_machine_work_offset(plate, machine)).flatten().map(Arc::new)
    };
    let setups =
        state.setups.iter().map(|plate| on_machine(plate).unwrap_or_else(|| plate.clone())).collect();
    WorkspaceState { setups, ..state.clone() }
}

/// `next` with its work origin joined to point `point` of its machine's table, at table X and Y
/// `at` (on the point without it), its position `basis`: its axes on the table and its height stay.
/// None where the table has no such point, or the work origin is not placed.
fn on_table_point(mut next: Setup, point: &str, at: Option<[f64; 2]>, basis: PositionBasis) -> Option<Setup> {
    let path = definition_of_assembly(&next.assembly, &next.source())?.table.clone();
    let to = GeometryRef {
        occurrence: next.assembly.machine.id.clone(),
        node: path,
        entity: Entity::point(point),
    };
    let (wcs, offset) = {
        let (resolved, table) = (next.resolved(), answer(next.table())?);
        let [px, py, pz] = answer(resolved.point_in(&to, &table))?.position;
        let wcs = answer(resolved.wcs())?;
        let frame = answer(resolved.frame_in(&wcs, &table))?;
        let [x, y] = at.unwrap_or([px, py]);
        (
            wcs.occurrence,
            Frame3 { origin: [round_nm(x - px), round_nm(y - py), frame.origin[2] - pz], ..frame },
        )
    };
    let member = next.assembly.find_mut(&wcs)?;
    member.relation = Some(Relation::Joint { to, origin: OwnRef::default(), offset });
    member.position_basis = basis;
    Some(next)
}
