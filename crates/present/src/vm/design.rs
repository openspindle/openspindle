//! A document in Design mode (model-tab-plan.md, "One model view, two modes"): a model of the
//! Models library (a machine, a fixture, any model), its tree and the panel of the node selected
//! in the sidebar, its 3D view beside them. Every field changes the model by one `ModelEdit`
//! (`ModelCmd::Edit`); a model that comes with the app is shown, and copied to be changed.

use openspindle_app::{Command, DocumentId, ModelCmd};
use openspindle_ports::Axis;
use openspindle_ports::composition::{Frame3, Limit, ModelEdit, Node, NodePath};
use openspindle_scene::PickId;

use super::{ActionVm, ModelPanelVm, PointPanelVm, TreeVm, ViewportVm};

/// The page of a model's document.
#[derive(Clone, Debug)]
pub struct DesignVm {
    pub document: DocumentId,
    /// The tree: its search, and the model with its Coordinates and the models it is made of
    /// under it.
    pub tree: TreeVm,
    /// The panel of the node selected.
    pub panel: DesignPanelVm,
    pub viewport: ViewportVm,
    /// Moving the part selected with drags in the view.
    pub moving: DesignMoveVm,
}

/// The Move tool of a model's view: its button and key (M), and the part it moves while it is on.
#[derive(Clone, Debug)]
pub struct DesignMoveVm {
    /// "Move (M)": pressed while it is on; unavailable, and why, where no part can move.
    pub tool: ActionVm,
    /// The part drags move; None while Move is off.
    pub target: Option<DesignMoveTarget>,
    /// Ends Move (Escape).
    pub end: Command,
}

/// The part Move works on, in the model's frame.
#[derive(Clone, Debug)]
pub struct DesignMoveTarget {
    /// Its name, over the hint.
    pub name: String,
    /// What the hint says while no drag is under way.
    pub hint: String,
    /// The solids of the part and the parts below it: a press on one grabs the part.
    pub grab: Vec<PickId>,
    /// Its box, with what is below it, where it is now.
    pub corners: [[f64; 3]; 8],
    /// The axes of the frame it is mounted in, as the model's: a move in the view is the
    /// coordinates of these along it in the mount.
    pub parent_axes: [[f64; 3]; 3],
    /// The model's id, and where the part is mounted now (mm).
    pub(crate) model: String,
    pub(crate) offset: [f64; 3],
    pub(crate) path: NodePath,
}

impl DesignMoveTarget {
    /// Moves the part by `delta` in the view (mm, the model's frame): its Offset in the frame it
    /// is mounted in changes by the same distance, as the panel's fields change it, in one edit.
    pub fn move_by(&self, delta: [f64; 3]) -> Command {
        let offset = std::array::from_fn(|axis| {
            let along = self.parent_axes[axis];
            let step = (0..3).map(|i| along[i] * delta[i]).sum::<f64>();
            micrometres(self.offset[axis] + step)
        });
        model_edit(&self.model, ModelEdit::MoveNode { node: self.path.clone(), offset })
    }

    /// The hint while a drag lasts: how far it has gone.
    pub fn drag_text(&self, delta: [f64; 3]) -> String {
        let signed = |v: f64| match micrometres(v) {
            v if v > 0.0 => format!("+{v}"),
            v => v.to_string(),
        };
        format!("X {}, Y {}, Z {} mm", signed(delta[0]), signed(delta[1]), signed(delta[2]))
    }
}

/// Rounded to the micrometre, without -0.
fn micrometres(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0 + 0.0
}

/// The panel of a node of the tree: the model's own and a model it is made of share one.
#[derive(Clone, Debug, PartialEq)]
pub enum DesignPanelVm {
    /// A node without a panel of its own (an Origin).
    Empty,
    /// The model itself, or a model it is made of.
    Model(Box<ModelPanelVm>),
    /// A named point.
    Point(Box<PointPanelVm>),
    /// A face, an edge or a vertex of a part's exact geometry.
    Entity(Box<EntityVm>),
}

/// A face, an edge or a vertex of a part's exact geometry, as its file has it: what it is (the
/// surface a face lies on, the curve an edge does) and its values, read-only.
#[derive(Clone, Debug, PartialEq)]
pub struct EntityVm {
    /// "Plane", "Cylinder", "Line", "Arc", "Vertex"…
    pub title: String,
    pub readings: Vec<super::ReadingVm>,
}

/// What changing the model `model` of the Models library by `edit` emits.
pub(crate) fn model_edit(model: &str, edit: ModelEdit) -> Command {
    Command::Model(ModelCmd::Edit { model: model.to_owned(), edit: Box::new(edit) })
}

/// Where a model is kept, and so what changing it emits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ModelPlace {
    /// The Models library: `ModelCmd::Edit`.
    Library,
    /// The project, one of its own (a stock): `Edit::ProjectModel`, an undo step of the project.
    Project,
}

impl ModelPlace {
    /// What changing the model `model` kept here by `edit` emits.
    pub(crate) fn edit(self, model: &str, edit: ModelEdit) -> Command {
        match self {
            Self::Library => model_edit(model, edit),
            Self::Project => Command::Edit(openspindle_ports::Edit::ProjectModel {
                model: model.to_owned(),
                edit: Box::new(edit),
            }),
        }
    }
}

/// Where the node down `path` from `root` is in the root's frame, every joint at 0.
pub(crate) fn frame_of(root: &Node, path: &NodePath) -> Option<Frame3> {
    let mut node = root;
    let mut frame = Frame3::IDENTITY;
    for id in path.ids() {
        node = node.child(id)?;
        frame = frame.compose(&node.transform);
    }
    Some(frame)
}

/// Which field of a model a text or number field changes.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ModelField {
    Name,
    NodeName(NodePath),
    /// One of a box's sizes.
    BoxSize(NodePath, Axis),
    /// One axis of a model's joint offset in its parent, mm.
    Offset(NodePath, Axis),
    /// One axis of a model's joint angle in its parent, degrees.
    Angle(NodePath, Axis),
    JointLimit(NodePath, Limit),
    PointName(NodePath, String),
    /// One axis of where a point is in its model's frame.
    PointAt(NodePath, String, Axis),
}

/// Where a model's text or number field goes: the model `model` changed in that field.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ModelFieldTarget {
    pub(crate) model: String,
    pub(crate) place: ModelPlace,
    pub(crate) field: ModelField,
}

impl ModelFieldTarget {
    /// The model with the text `text` in its field; None for a number's field.
    pub(crate) fn text(&self, text: &str) -> Option<Command> {
        let name = text.to_owned();
        let edit = match &self.field {
            ModelField::Name => ModelEdit::Rename { name },
            ModelField::NodeName(node) => ModelEdit::NodeName { node: node.clone(), name },
            ModelField::PointName(node, id) => {
                ModelEdit::PointName { node: node.clone(), id: id.clone(), name }
            }
            _ => return None,
        };
        Some(self.place.edit(&self.model, edit))
    }

    /// The model with the number `value` in its field; None for a text's field.
    pub(crate) fn number(&self, value: f64) -> Option<Command> {
        let edit = match &self.field {
            ModelField::BoxSize(node, axis) => {
                ModelEdit::BoxSize { node: node.clone(), axis: *axis, size: value }
            }
            ModelField::Offset(node, axis) => ModelEdit::Offset { node: node.clone(), axis: *axis, value },
            ModelField::Angle(node, axis) => {
                ModelEdit::Angle { node: node.clone(), axis: *axis, degrees: value }
            }
            ModelField::JointLimit(node, limit) => {
                ModelEdit::JointLimit { node: node.clone(), limit: *limit, value }
            }
            ModelField::PointAt(node, id, axis) => {
                ModelEdit::PointAt { node: node.clone(), id: id.clone(), axis: *axis, value }
            }
            _ => return None,
        };
        Some(self.place.edit(&self.model, edit))
    }
}
