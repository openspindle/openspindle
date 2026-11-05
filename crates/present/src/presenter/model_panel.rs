//! The one builder of a model's panel (`ModelPanelVm`), whatever it is of: a node of a model of
//! the Models library (on its page, or the model an occurrence in a setup is of), an occurrence's node in a
//! setup, or both. Each field comes from what says it: the model's name, categories, material, a
//! box's size and joint from the model, edited in the library (`ModelCmd::Edit`); an occurrence's
//! name, joint (the relation that places it), constraints, joint position and flags from the
//! setup, edited there (`Edit::Occurrence`). The stock is a model of the project's, edited there
//! (`Edit::ProjectModel`), whose physical material its panel sets too.

use openspindle_app::AppState;
use openspindle_ports::composition::{
    Category, JointMotion, Limit, MeshSource, ModelEdit, ModelRef, Node, NodeOutline, NodePath,
};
use openspindle_ports::host::ModelInfo;

use super::design_inspector::Editor;
use super::model_tree::category_label;
use super::relation::Relating;
use crate::vm::{
    AxesFieldVm, CheckListVm, FieldKindVm, FieldVm, JointFieldsVm, ModelField, ModelPanelVm, NumberFieldVm,
    SelectFieldVm, ToggleVm,
};

/// The Models library's model the occurrence `member` is of: the one its name finds, else the one of its
/// id.
pub(super) fn library_model<'a>(state: &'a AppState, member: &NodeOutline) -> Option<&'a ModelInfo> {
    let listed = state.model_library.list.as_deref().unwrap_or_default();
    let named = listed.iter().find(|model| Some(&model.key) == member.key.as_ref());
    named.or_else(|| listed.iter().find(|model| Some(&model.id) == member.model.as_ref()))
}

/// A node of a model of the Models library: the model's own for the root.
pub(super) struct ModelNode<'a> {
    pub editor: Editor<'a>,
    pub path: NodePath,
}

/// An occurrence's node in a setup: its root, or a model its model is made of.
pub(super) struct UseNode<'a> {
    pub relating: Relating<'a>,
    pub node: &'a NodeOutline,
    /// It is the setup's stock: its model's physical material is the stock's, which the panel
    /// sets.
    pub stock: bool,
    /// An occurrence's flags; none for the machine and the work origin.
    pub flags: Vec<ToggleVm>,
}

/// The panel of `model`'s node, `member`'s, or both; None where neither is there any more.
pub(super) fn panel(model: Option<&ModelNode>, member: Option<UseNode>) -> Option<ModelPanelVm> {
    let held = model.and_then(|model| Some((model, model.editor.model().root.at(&model.path)?)));
    let root = match (&member, &held) {
        (Some(member), _) => member.node.node.node.is_root(),
        (None, Some((model, _))) => model.path.is_root(),
        (None, None) => return None,
    };
    let title = match (&member, &held) {
        (Some(member), _) => member.node.name.clone(),
        (None, Some((model, _))) if root => model.editor.model().name.clone(),
        (None, Some((_, node))) => node.name.clone(),
        (None, None) => return None,
    };
    let key = match (&member, &held) {
        (Some(member), _) => format!("{}:{}", member.relating.setup.id, member.node.node),
        (None, Some((model, _))) => format!("model:{}:{}", model.editor.model().id, model.path),
        (None, None) => return None,
    };
    let in_setup = member.is_some();
    let (stock, member) = match member {
        Some(UseNode { stock, relating, node, flags }) => (stock, Some((relating, node, flags))),
        None => (false, None),
    };
    let model_side = held.map(|(model, node)| ModelSide { model, node, root });
    let name = match (&member, &model_side) {
        (Some((relating, node, _)), _) if root => Some(FieldVm::new(FieldKindVm::Text(relating.name(node)))),
        (_, Some(side)) => side.name(),
        (_, None) => None,
    };
    let material = model_side.as_ref().and_then(ModelSide::material);
    let physical_material = model_side.as_ref().filter(|_| stock).and_then(ModelSide::physical_material);
    let size = model_side.as_ref().and_then(ModelSide::size);
    // An occurrence's root is joined by its relation; a model it is made of by its model's joint, held by
    // the occurrence where it moves.
    let (joint, constraints) = match (&member, &model_side) {
        (Some((relating, _, _)), _) if root => relating.placement(),
        (member, side) => {
            let position = member.as_ref().and_then(|(relating, node, _)| relating.position(node));
            let mut joint = side.as_ref().and_then(ModelSide::joint);
            match (&mut joint, position) {
                (Some(joint), position) => joint.position = position,
                (None, Some(position)) => {
                    joint = Some(JointFieldsVm { position: Some(position), ..JointFieldsVm::empty() })
                }
                (None, None) => {}
            }
            (joint, None)
        }
    };
    let (problems, flags) = match member {
        Some((_, node, flags)) => (node.problems.clone(), flags),
        None => (Vec::new(), Vec::new()),
    };
    Some(ModelPanelVm {
        key,
        title,
        problems,
        name,
        categories: model_side.as_ref().filter(|_| !in_setup).and_then(ModelSide::categories),
        material,
        physical_material,
        size,
        joint,
        constraints,
        flags,
    })
}

impl JointFieldsVm {
    /// A joint field set with nothing in it yet.
    fn empty() -> Self {
        Self {
            legend: JOINT,
            kind: None,
            to: None,
            from: None,
            offset: None,
            angle: None,
            axis: None,
            range: Vec::new(),
            position: None,
        }
    }
}

/// "Joint": the legend over a joint's fields.
pub(super) const JOINT: &str = "Joint";

/// The fields a model's node gives its panel.
struct ModelSide<'a> {
    model: &'a ModelNode<'a>,
    node: &'a Node,
    root: bool,
}

impl ModelSide<'_> {
    fn editor(&self) -> &Editor<'_> {
        &self.model.editor
    }

    fn path(&self) -> &NodePath {
        &self.model.path
    }

    fn name(&self) -> Option<FieldVm> {
        let editor = self.editor();
        let (value, field) = match self.root {
            true => (editor.model().name.as_str(), ModelField::Name),
            false => (self.node.name.as_str(), ModelField::NodeName(self.path().clone())),
        };
        editor.field(FieldKindVm::Text(editor.text("Name", value, field).with_placeholder("Name of Model")))
    }

    /// "Categories": Machine and Fixture, the model's root's alone. Stock and the part belong to
    /// a project, not to the library.
    fn categories(&self) -> Option<FieldVm> {
        let editor = self.editor();
        let model = editor.model();
        let tag = |category: Category| {
            let on = model.categories.contains(&category);
            let label = category_label(category);
            let action = editor.edit(label, ModelEdit::Tag { category, on: !on });
            ToggleVm { label: label.to_owned(), on: Some(on), action, hint: None }
        };
        let checks =
            CheckListVm { label: "Categories", items: vec![tag(Category::Machine), tag(Category::Fixture)] };
        self.root.then(|| editor.field(FieldKindVm::Checks(checks))).flatten()
    }

    /// "Physical Material": what the stock is made of, apart from how it is drawn; the
    /// materials stock can be of, an unknown one it is of first.
    fn physical_material(&self) -> Option<FieldVm> {
        let editor = self.editor();
        let held = editor.model().physical_material.clone();
        let known = &editor.state.workspace.outline.stock_materials;
        let unknown = held.clone().filter(|held| !known.contains(held));
        let materials: Vec<String> = unknown.into_iter().chain(known.iter().cloned()).collect();
        let options = materials
            .iter()
            .map(|material| {
                editor
                    .edit(material.clone(), ModelEdit::PhysicalMaterial { material: Some(material.clone()) })
            })
            .collect();
        let selected = materials.iter().position(|material| Some(material) == held.as_ref());
        let select = SelectFieldVm::new("Physical Material", options, selected)
            .with_placeholder("Select Physical Material");
        editor.field(FieldKindVm::Select(select))
    }

    fn material(&self) -> Option<FieldVm> {
        let editor = self.editor();
        let select = super::materials::field(editor, self.path());
        editor.field(FieldKindVm::Select(select))
    }

    /// "Size": a box's X, Y and Z, for a node that draws one.
    fn size(&self) -> Option<FieldVm> {
        let Some(MeshSource { source: ModelRef::Box { size }, .. }) = &self.node.mesh else {
            return None;
        };
        let path = self.path();
        let fields = self.editor().axes("Size", *size, "mm", |axis| ModelField::BoxSize(path.clone(), axis));
        self.editor().field(FieldKindVm::Axes(axes_field("Size", fields.to_vec())))
    }

    /// "Joint", below the root: Rigid, Slider or Revolute; its offset and angle in its parent;
    /// and for a Slider or Revolute along or about which of its axes, and how far.
    fn joint(&self) -> Option<JointFieldsVm> {
        if self.root {
            return None;
        }
        let (editor, path, node) = (self.editor(), self.path(), self.node);
        let with_joint = |label: &str, joint: JointMotion| {
            editor.edit(label, ModelEdit::Joint { node: path.clone(), joint })
        };
        let (axis, unit) = match node.joint {
            JointMotion::Rigid => (None, "mm"),
            JointMotion::Slider { axis, .. } => (Some(axis), "mm"),
            JointMotion::Revolute { axis, .. } => (Some(axis), "°"),
        };
        let kind = SelectFieldVm::marked(
            "Motion",
            vec![
                (node.joint.is_rigid(), with_joint("Rigid", JointMotion::Rigid)),
                (
                    matches!(node.joint, JointMotion::Slider { .. }),
                    with_joint(
                        "Slider",
                        JointMotion::Slider { axis: axis.unwrap_or([1.0, 0.0, 0.0]), min: 0.0, max: 100.0 },
                    ),
                ),
                (
                    matches!(node.joint, JointMotion::Revolute { .. }),
                    with_joint(
                        "Revolute",
                        JointMotion::Revolute {
                            axis: axis.unwrap_or([0.0, 0.0, 1.0]),
                            min: -180.0,
                            max: 180.0,
                        },
                    ),
                ),
            ],
        );
        let along = |label: &str, direction: [f64; 3]| {
            let joint = match node.joint {
                JointMotion::Rigid => JointMotion::Rigid,
                JointMotion::Slider { min, max, .. } => JointMotion::Slider { axis: direction, min, max },
                JointMotion::Revolute { min, max, .. } => JointMotion::Revolute { axis: direction, min, max },
            };
            (axis == Some(direction), with_joint(label, joint))
        };
        let axis_select = axis.map(|_| {
            SelectFieldVm::marked(
                "Axis",
                AXES.iter().map(|(label, direction)| along(label, *direction)).collect(),
            )
        });
        let range = node.joint.limits().map_or_else(Vec::new, |(min, max)| {
            [
                editor
                    .number("Minimum", min, unit, ModelField::JointLimit(path.clone(), Limit::Minimum))
                    .with_key("min"),
                editor
                    .number("Maximum", max, unit, ModelField::JointLimit(path.clone(), Limit::Maximum))
                    .with_key("max"),
            ]
            .into_iter()
            .filter_map(|limit| editor.field(FieldKindVm::Number(limit)))
            .collect()
        });
        let offset =
            editor.axes("Offset", node.transform.origin, "mm", |axis| ModelField::Offset(path.clone(), axis));
        let angle = editor
            .axes("Angle", node.transform.euler_angles(), "°", |axis| ModelField::Angle(path.clone(), axis));
        Some(JointFieldsVm {
            kind: editor.field(FieldKindVm::Select(kind)),
            offset: editor.field(FieldKindVm::Axes(axes_field("Offset", offset.to_vec()))),
            angle: editor.field(FieldKindVm::Axes(axes_field("Angle", angle.to_vec()))),
            axis: axis_select.and_then(|axis| editor.field(FieldKindVm::Select(axis))),
            range,
            ..JointFieldsVm::empty()
        })
    }
}

/// The directions a joint moves along or about, in its own axes.
pub(super) const AXES: [(&str, [f64; 3]); 6] = [
    ("+X", [1.0, 0.0, 0.0]),
    ("−X", [-1.0, 0.0, 0.0]),
    ("+Y", [0.0, 1.0, 0.0]),
    ("−Y", [0.0, -1.0, 0.0]),
    ("+Z", [0.0, 0.0, 1.0]),
    ("−Z", [0.0, 0.0, -1.0]),
];

/// `fields`, one to a row, `label` on the first.
pub(super) fn axes_field(label: &str, fields: Vec<NumberFieldVm>) -> AxesFieldVm {
    AxesFieldVm { label: label.to_owned(), hint: None, fields }
}
