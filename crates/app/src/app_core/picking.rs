//! Picking in the 3D view for an operation:
//! a path of its toolpath to suppress or run again, the point its probing starts at, or an edge
//! for its outline to trace. While it lasts a click picks instead of selecting; each pick is one
//! undo step, and nothing is sent to the machine.

use openspindle_ports::{
    FlowReason, OperationId, OperationOutline, OperationParts, ParamKey, ParamValue, ProjectReason,
    SetupOutline,
};

// The core's own types and imports (`Core`, `Event`, the ports and the state).
use super::*;
use crate::command::{ArrangeTool, PickMode, RelationSlot};
use openspindle_ports::composition::{
    Constraint, Datum, JointState, NodeId, NodeOutline, NodeRef, OccurrenceEdit, OwnRef, Relation,
};

impl Core {
    pub(super) fn picking(&mut self, cmd: PrepareCmd) {
        let prepare = &mut self.state.prepare;
        match cmd {
            PrepareCmd::Pick(mode) => {
                // Picking ends Move.
                if mode.is_some() {
                    prepare.arrange = ArrangeTool::None;
                }
                prepare.picking = mode;
                prepare.pick_hover = None;
            }
            PrepareCmd::PickHover(hover) => {
                prepare.pick_hover = hover.filter(|_| prepare.picking.is_some());
            }
            PrepareCmd::PickAt { point, index, .. } => self.pick_at(point, index),
            _ => {}
        }
    }

    /// Ends picking once what it picks for is no longer what the inspector shows: its operation
    /// (when the operation's editor goes), or for an occurrence's point, the setup's own
    /// inspector.
    pub(super) fn picking_follows_selection(&mut self) {
        let prepare = &self.state.prepare;
        let Some(mode) = &prepare.picking else { return };
        let shown = shown_operation(&self.state);
        let still = match mode.operation() {
            Some(operation) => shown == Some((mode.setup(), operation)),
            None => shown.is_none() && self.state.workspace.outline.selected.as_ref() == Some(mode.setup()),
        };
        if !still {
            self.state.prepare.picking = None;
            self.state.prepare.pick_hover = None;
        }
    }

    /// The pick's change: a path suppressed or run again, the probing start set where it was
    /// picked (which ends picking), an edge traced or no longer, or a point of a
    /// occurrence's relation (which ends picking too).
    fn pick_at(&mut self, point: [f64; 3], index: Option<u32>) {
        let Some(mode) = self.state.prepare.picking.clone() else {
            return self.refuse_with(NOT_PICKING);
        };
        if let PickMode::Flow { .. } = mode {
            return self.flow_picked(point);
        }
        let made = {
            let state = &self.state;
            match &mode {
                PickMode::UsePoint { setup: plate, id, slot } => {
                    use_point_pick(state, plate, id, slot, index)
                }
                _ => match picked(state, &mode) {
                    Ok((plate, operation)) => match &mode {
                        PickMode::Paths { .. } => toggled_path(state, plate, operation, index),
                        PickMode::Point { key, .. } => {
                            Ok(param(plate, operation, key, ParamValue::Point(point)))
                        }
                        PickMode::Edges { key, .. } => toggled_edge(plate, operation, key, index),
                        PickMode::Datum { .. } => picked_datum(plate, operation, index),
                        PickMode::Flow { .. } | PickMode::UsePoint { .. } | PickMode::ModelPoint { .. } => {
                            Err(NOT_PICKING.into())
                        }
                    },
                    Err(reason) => Err(reason),
                },
            }
        };
        if matches!(mode, PickMode::Point { .. } | PickMode::Datum { .. } | PickMode::UsePoint { .. }) {
            self.state.prepare.picking = None;
            self.state.prepare.pick_hover = None;
        }
        match made {
            Ok(edit) => self.edit(edit),
            Err(reason) => self.refuse_with(reason),
        }
    }
}

/// Whether picking can start (`Pick(Some(..))`) or a pick can be made: with the project in
/// front in Manufacture mode, for an operation that is on its setup.
pub(crate) fn picking_availability(state: &AppState, cmd: &PrepareCmd) -> Availability {
    if !state.shell.preparing() {
        return Availability::unavailable(ProjectReason::PickInFront);
    }
    let mode = match cmd {
        PrepareCmd::Pick(Some(mode)) => mode,
        PrepareCmd::PickAt { .. } => match &state.prepare.picking {
            Some(mode) => mode,
            None => return Availability::unavailable(NOT_PICKING),
        },
        _ => return Availability::allowed(),
    };
    if let PickMode::Flow { setup: plate, operation } = mode {
        let on_position = state.prepare.flow.as_ref().is_some_and(|flow| {
            flow.subject.setup() == plate
                && flow.subject.operation() == operation.as_ref()
                && flow.step_kind() == Some(crate::state::StepKind::Position)
        });
        if !on_position {
            return Availability::unavailable(ProjectReason::PickOnPositionStep);
        }
    }
    // While a flow is open, what its operation probes is picked on its Choose step alone, and
    // not while its run goes.
    if let (PickMode::Datum { .. }, Some(flow)) = (mode, &state.prepare.flow) {
        if flow.running() {
            return Availability::unavailable(FlowReason::Running);
        }
        if flow.step_kind() != Some(crate::state::StepKind::Choose) {
            return Availability::unavailable(ProjectReason::PickOnChooseStep);
        }
    }
    let found = match mode {
        PickMode::UsePoint { setup: plate, id, .. } => use_pickable(state, plate, id),
        // The view sends the model's edit itself (`ModelCmd::Edit`).
        PickMode::ModelPoint { setup: plate, .. } => picked_setup(state, plate).map(|_| ()),
        // A strategy's run picks on its setup alone.
        PickMode::Flow { setup: plate, operation: None } => picked_setup(state, plate).map(|_| ()),
        _ => picked(state, mode).and_then(|(_, operation)| start_pickable(mode, operation)),
    };
    match found {
        Ok(()) => Availability::allowed(),
        Err(reason) => Availability::unavailable(reason),
    }
}

const NOT_PICKING: ProjectReason = ProjectReason::NothingPicked;

/// The root of the occurrence `id` of `setup`'s composition, as the outline has it now.
fn picked_use<'a>(
    state: &'a AppState,
    plate: &SetupId,
    id: &NodeId,
) -> Result<(&'a NodeOutline, &'a NodeOutline), Reason> {
    let root = picked_setup(state, plate)?.assembly.root.as_ref().ok_or(ProjectReason::SetupPlacesNothing)?;
    let member = root.find(&NodeRef::root(id)).ok_or(ProjectReason::NoLongerOnSetup)?;
    Ok((root, member))
}

/// Whether a point of the occurrence `id`'s relation can be picked: it is on the setup and not grounded.
fn use_pickable(state: &AppState, plate: &SetupId, id: &NodeId) -> Result<(), Reason> {
    let (_, member) = picked_use(state, plate, id)?;
    match member.grounded {
        true => Err(format!("{} is grounded. Unground it to move it.", member.name).into()),
        false => Ok(()),
    }
}

/// The edit of the occurrence `id` a pick of point `index` (of `NodeOutline::relation_points`) makes:
/// its relation with that point in `slot`, or its jointed node touching it.
fn use_point_pick(
    state: &AppState,
    plate: &SetupId,
    id: &NodeId,
    slot: &RelationSlot,
    index: Option<u32>,
) -> Result<Edit, Reason> {
    let (_, member) = picked_use(state, plate, id)?;
    let points = picked_setup(state, plate)?.relation_points(id);
    let picked = index
        .and_then(|index| points.get(usize::try_from(index).ok()?))
        .map(|point| point.point.clone())
        .ok_or(ProjectReason::ClickAPoint)?;
    let edit = match slot {
        RelationSlot::On | RelationSlot::Mate { .. } => {
            let mut relation = member.relation.clone().ok_or(ProjectReason::NotRelated)?;
            match (slot, &mut relation) {
                (RelationSlot::On, Relation::Joint { to: on, .. }) => *on = picked,
                // One past its mates: a new one, resting on the point by its Origin until its kind
                // and own point are chosen.
                (RelationSlot::Mate { index }, Relation::Constrained { constraints: mates, .. })
                    if *index == mates.len() =>
                {
                    mates.push(Constraint::Coplanar {
                        own: OwnRef::default(),
                        other: picked,
                        datum: Datum::Primary,
                    });
                }
                (RelationSlot::Mate { index }, Relation::Constrained { constraints: mates, .. }) => {
                    let mate = mates.get_mut(*index).ok_or(ProjectReason::ConstraintGone)?;
                    *mate = Constraint::of(mate.kind(), mate.own().clone(), picked);
                }
                _ => return Err(ProjectReason::RelationChanged.into()),
            }
            OccurrenceEdit::Mount { id: id.clone(), relation }
        }
        RelationSlot::Touch { node } => {
            let jointed = member.find(&NodeRef::new(id, node.clone())).ok_or(ProjectReason::ModelGone)?;
            let own = match jointed.joint.as_ref().and_then(|joint| joint.state.as_ref()) {
                Some(JointState::Contact { own, .. }) => own.clone(),
                _ => jointed.touching_point().ok_or(ProjectReason::NoTouchPoint)?,
            };
            OccurrenceEdit::Joint {
                id: id.clone(),
                node: node.clone(),
                state: Some(JointState::Contact { own, other: picked }),
            }
        }
    };
    Ok(Edit::Occurrence { setup: plate.clone(), edit: Box::new(edit), model: None })
}

/// Whether the operation's start can be picked, as the outline carries it (a picked start is
/// kept from one of the setup's anchors); other picks are not refused here.
fn start_pickable(mode: &PickMode, operation: &OperationOutline) -> Result<(), Reason> {
    match (mode, &operation.pick_start) {
        (PickMode::Point { key, .. }, Some(reason)) if *key == ParamKey::PlacementPick => {
            Err(reason.clone().into())
        }
        _ => Ok(()),
    }
}

/// The setup a pick is for, as the outline has it now.
fn picked_setup<'a>(state: &'a AppState, plate: &SetupId) -> Result<&'a SetupOutline, Reason> {
    state.workspace.outline.setup(plate).ok_or_else(|| FlowReason::SetupGone.into())
}

/// The setup and operation a pick is for, as the outline has them now.
fn picked<'a>(
    state: &'a AppState,
    mode: &PickMode,
) -> Result<(&'a SetupOutline, &'a OperationOutline), Reason> {
    let plate = picked_setup(state, mode.setup())?;
    let operation = plate
        .operations
        .iter()
        .find(|operation| Some(&operation.id) == mode.operation())
        .ok_or(FlowReason::OperationGone)?;
    Ok((plate, operation))
}

/// The operation the inspector shows: the first of the selection on the selected setup, or the
/// one a selected section or path belongs to.
fn shown_operation(state: &AppState) -> Option<(&SetupId, &OperationId)> {
    let plate = state.workspace.outline.selected.as_ref()?;
    state.prepare.selection.iter().find_map(|item| match item {
        ItemRef::Operation { setup: owner, operation }
        | ItemRef::Section { setup: owner, operation, .. }
        | ItemRef::Path { setup: owner, operation, .. }
            if owner == plate =>
        {
            Some((plate, operation))
        }
        _ => None,
    })
}

fn param(plate: &SetupOutline, operation: &OperationOutline, key: &ParamKey, value: ParamValue) -> Edit {
    Edit::OperationParam {
        setup: plate.id.clone(),
        operation: operation.id.clone(),
        key: key.clone(),
        value,
        expected_revision: None,
    }
}

/// The operation's paths with path `index` suppressed, or run again; kept points that match no path
/// stay.
fn toggled_path(
    state: &AppState,
    plate: &SetupOutline,
    operation: &OperationOutline,
    index: Option<u32>,
) -> Result<Edit, Reason> {
    let parts: Option<&OperationParts> = state
        .toolpaths
        .get(&plate.id)
        .and_then(|slot| slot.ready())
        .and_then(|data| data.parts.iter().find(|parts| parts.operation == operation.id));
    let Some(parts) = parts else {
        return Err(ProjectReason::PathsNotReady.into());
    };
    let index = index
        .and_then(|index| usize::try_from(index).ok())
        .filter(|index| *index < parts.points.len())
        .ok_or(ProjectReason::PathGone)?;
    let chosen = parts
        .points
        .iter()
        .zip(&parts.suppressed)
        .enumerate()
        .filter(|(at, (_, suppressed))| **suppressed != (*at == index))
        .map(|(_, (point, _))| *point);
    let points = parts.unmatched.iter().copied().chain(chosen).collect();
    Ok(Edit::OperationSuppressParts { setup: plate.id.clone(), operation: operation.id.clone(), points })
}

/// The operation probing the reference target `index` (`OperationOutline::datum_targets`).
fn picked_datum(
    plate: &SetupOutline,
    operation: &OperationOutline,
    index: Option<u32>,
) -> Result<Edit, Reason> {
    let target = index
        .and_then(|index| usize::try_from(index).ok())
        .and_then(|index| operation.datum_targets.get(index))
        .ok_or(ProjectReason::ClickCornerOrEdge)?;
    Ok(param(plate, operation, &ParamKey::OriginDatum, ParamValue::Choice(target.value.clone())))
}

/// The outline's traced edges with edge `index` added, or dropped when it was traced
fn toggled_edge(
    plate: &SetupOutline,
    operation: &OperationOutline,
    key: &ParamKey,
    index: Option<u32>,
) -> Result<Edit, Reason> {
    let clicked = index
        .and_then(|index| plate.edges().get(usize::try_from(index).ok()?).map(|edge| edge.edge.clone()))
        .ok_or(ProjectReason::ClickEdge)?;
    let mut edges = match operation.params.iter().find(|param| param.key == *key).map(|param| &param.value) {
        Some(ParamValue::Edges(edges)) => edges.clone(),
        // One edge, as a choice (an inspection's, Unset before one is chosen): the edge clicked is
        // the one.
        Some(ParamValue::Choice(_) | ParamValue::Unset) => {
            return Ok(param(plate, operation, key, ParamValue::Edges(vec![clicked])));
        }
        _ => return Err(ProjectReason::NoTracedEdges.into()),
    };
    match edges.iter().position(|edge| *edge == clicked) {
        Some(at) => {
            edges.remove(at);
        }
        None => edges.push(clicked),
    }
    Ok(param(plate, operation, key, ParamValue::Edges(edges)))
}
