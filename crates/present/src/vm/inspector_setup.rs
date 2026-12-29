//! The inspector's view models (P17): which panel shows, by what is selected in the tree: the
//! setup's, any node's of its composition (the machine, a fixture, the stock, the part, a model
//! they are made of), a point's, an operation's (F6) or a coordinate's; with the project review
//! dialog.

use openspindle_app::Command;
use openspindle_ports::composition::{Frame3, JointState, NodeId, NodePath, OccurrenceEdit, Relation};
use openspindle_ports::{Edit, SetupId, SetupPatch};

use super::{EmptyVm, FieldGroupVm, ModelPanelVm, OperationInspectorVm, PointPanelVm};

/// The inspector under the setup tree.
#[derive(Clone, Debug, PartialEq)]
// Built afresh each frame and moved once: boxing would only add an allocation.
#[allow(clippy::large_enum_variant)]
pub enum InspectorVm {
    /// "No setup" / "Add a setup, or import an NC program.", as an empty state.
    Empty(EmptyVm),
    /// What is selected in the tree has no panel of its own: nothing shows.
    Nothing,
    /// The setup itself is selected: its panel.
    Setup(SetupInspectorVm),
    /// An operation of the selected setup is selected: its own inspector.
    Operation(Box<OperationInspectorVm>),
    /// A node of the setup's assembly: an occurrence (the machine, a fixture, the stock, the part) or
    /// a model one is made of.
    Model(Box<ModelPanelVm>),
    /// A point of a node, its Origin, or a coordinate of the setup's Coordinates.
    Point(Box<PointPanelVm>),
}

/// The selected setup's panel: its name and machine, then its accessories.
#[derive(Clone, Debug, PartialEq)]
pub struct SetupInspectorVm {
    pub id: SetupId,
    /// The panel's title: the setup's name.
    pub title: String,
    pub groups: Vec<FieldGroupVm>,
}

// ---------------------------------------------------------------------------------------------
// Nodes

/// Which number of an occurrence's relation a field sets.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum RelationField {
    /// One axis of a Placed relation's offset, mm.
    Offset(usize),
    /// One axis of a Placed relation's angle, degrees.
    Angle(usize),
    /// X or Y (0, 1) along what a Mated relation leaves free, mm; or its turn (2), degrees.
    Free(usize),
}

/// Where a relation's number goes: the occurrence mounted by its relation with that number changed.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct RelationTarget {
    pub(crate) setup: SetupId,
    pub(crate) id: NodeId,
    pub(crate) relation: Relation,
    pub(crate) field: RelationField,
}

impl RelationTarget {
    pub(crate) fn command(&self, value: f64) -> Option<Command> {
        let turned = |frame: &Frame3, axis: usize, degrees: f64| {
            let mut angles = frame.euler_angles();
            *angles.get_mut(axis)? = degrees;
            Some(Frame3::euler(angles).with_origin(frame.origin))
        };
        let mut relation = self.relation.clone();
        match (&mut relation, self.field) {
            (Relation::Joint { offset, .. }, RelationField::Offset(axis)) => {
                *offset.origin.get_mut(axis)? = value;
            }
            (Relation::Joint { offset, .. }, RelationField::Angle(axis)) => {
                *offset = turned(offset, axis, value)?
            }
            (Relation::Constrained { dof_offset: free, .. }, RelationField::Free(2)) => {
                *free = turned(free, 2, value)?
            }
            (Relation::Constrained { dof_offset: free, .. }, RelationField::Free(axis)) => {
                *free.origin.get_mut(axis)? = value
            }
            _ => return None,
        }
        let edit = OccurrenceEdit::Mount { id: self.id.clone(), relation };
        Some(Command::Edit(Edit::Occurrence { setup: self.setup.clone(), edit: Box::new(edit), model: None }))
    }
}

/// Where a joint's number goes: the occurrence's jointed node at that value.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct JointTarget {
    pub(crate) setup: SetupId,
    pub(crate) id: NodeId,
    pub(crate) node: NodePath,
}

impl JointTarget {
    pub(crate) fn command(&self, value: f64) -> Command {
        let edit = OccurrenceEdit::Joint {
            id: self.id.clone(),
            node: self.node.clone(),
            state: Some(JointState::Value { value }),
        };
        Command::Edit(Edit::Occurrence { setup: self.setup.clone(), edit: Box::new(edit), model: None })
    }
}

// ---------------------------------------------------------------------------------------------
// Edits

pub(crate) fn setup(plate: &SetupId, patch: SetupPatch) -> Edit {
    Edit::SetupAssists { setup: plate.clone(), patch: Box::new(patch) }
}
