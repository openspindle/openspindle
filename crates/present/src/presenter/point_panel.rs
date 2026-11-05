//! The one builder of a point's panel (`PointPanelVm`), whatever it is of: a named point of a model
//! of the Models library (on its page, or of an occurrence in a setup), an Origin, or a coordinate of a
//! setup. A model's point has its name, feature, direction and position from the model, edited
//! in the library (`ModelCmd::Edit`); where the setup places it, its WCS and machine
//! positions follow as read-only rows.

use openspindle_ports::Axis;
use openspindle_ports::composition::{FeatureOfSize, ModelEdit, NodePath};

use super::design_inspector::Editor;
use super::model_panel::{AXES, axes_field};
use crate::vm::{
    ActionVm, FieldKindVm, FieldVm, ModelField, PointPanelVm, SelectFieldVm, TextFieldVm, XyzRowVm,
};

/// A named point of a model of the Models library: the point `id` of its node at `holder`, and
/// Pick where it can be picked in the view.
pub(super) struct ModelPoint<'a> {
    pub editor: Editor<'a>,
    pub holder: NodePath,
    pub id: String,
    pub pick: Option<ActionVm>,
}

/// What a point's panel is of.
pub(super) struct PointSubject<'a> {
    /// What its controls are kept by.
    pub key: String,
    /// Its name, where nothing names it better (a model's point is named by the model).
    pub title: String,
    /// Its name field, where the setup keeps the point (a saved position).
    pub name: Option<TextFieldVm>,
    pub model: Option<ModelPoint<'a>>,
    /// Where the setup places it, as read-only rows.
    pub readings: Vec<XyzRowVm>,
}

/// The panel of `subject`.
pub(super) fn panel(subject: PointSubject) -> PointPanelVm {
    let PointSubject { key, title, name, model, readings } = subject;
    let mut panel = PointPanelVm {
        key,
        title,
        name: name.map(|name| FieldVm::new(FieldKindVm::Text(name))),
        feature: None,
        direction: None,
        position: None,
        pick: None,
        readings,
    };
    if let Some(model) = &model {
        model.fill(&mut panel);
    }
    panel
}

impl ModelPoint<'_> {
    /// `panel` with the model's point: its name, feature, direction and position, and Pick for a
    /// model that can change.
    fn fill(&self, panel: &mut PointPanelVm) {
        let (editor, holder, id) = (&self.editor, &self.holder, self.id.as_str());
        let Some(point) = editor.model().root.at(holder).and_then(|node| node.point(id)) else { return };
        let (node, point_id) = (holder.clone(), id.to_owned());
        let feature = |label: &str, feature: Option<FeatureOfSize>| {
            let edit = ModelEdit::PointFeature { node: node.clone(), id: point_id.clone(), feature };
            (point.feature == feature, editor.edit(label, edit))
        };
        let faces = |label: &str, axis: [f64; 3]| {
            let edit =
                ModelEdit::PointDirection { node: node.clone(), id: point_id.clone(), direction: Some(axis) };
            (point.direction == Some(axis), editor.edit(label, edit))
        };
        let field = |axis: Axis| ModelField::PointAt(holder.clone(), id.to_owned(), axis);
        panel.title = point.name.clone();
        panel.name = editor.field(FieldKindVm::Text(
            editor
                .text("Name", &point.name, ModelField::PointName(holder.clone(), id.to_owned()))
                .with_placeholder("Name of Point"),
        ));
        panel.feature = editor.field(FieldKindVm::Select(
            SelectFieldVm::marked(
                "Feature of Size",
                vec![
                    feature("Internal", Some(FeatureOfSize::Internal)),
                    feature("External", Some(FeatureOfSize::External)),
                ],
            )
            .with_placeholder("Select Feature"),
        ));
        panel.direction = editor.field(FieldKindVm::Select(
            SelectFieldVm::marked(
                "Direction",
                AXES.iter().map(|(label, direction)| faces(label, *direction)).collect(),
            )
            .with_placeholder("Select Direction"),
        ));
        let position = axes_field("Position", editor.axes("Position", point.position, "mm", field).to_vec());
        panel.position = editor.field(FieldKindVm::Axes(position));
        panel.pick = self.pick.clone().filter(|_| editor.locked.is_none());
    }
}
