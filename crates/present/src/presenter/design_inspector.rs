//! A model's document's panel and edits (model-tab-plan.md, "Model panel"): every field changes
//! the model by one `ModelEdit` (`ModelCmd::Edit`). The model and a model it is made
//! of have the model panel (`model_panel`), a point its own; the tree's rows add and remove them.
//! A model that comes with the app shows them all, refused, and Copy to My Models.

use openspindle_app::{AppState, Command, ModelCmd};
use openspindle_ports::Axis;
use openspindle_ports::composition::{
    Curve, Entity, FeatureOfSize, Model, ModelEdit, NodePath, Surface, vec3,
};
use openspindle_ports::host::ModelInfo;

use super::action;
use super::model_panel::ModelNode;
use super::point_panel::{ModelPoint, PointSubject};
use crate::format::{axis_letter, millimetres_trimmed};
use crate::icon::IconId;
use crate::vm::{
    ActionVm, DesignPanelVm, EntityVm, FieldKindVm, FieldVm, ModelField, ModelFieldTarget, ModelPlace,
    NumberFieldVm, NumberTarget, ReadingVm, TextFieldVm, TextTarget,
};

/// Why a field of a model that comes with the app, or one of its own materials, is refused.
pub(super) const COPY_FIRST: &str = "Read-only. Copy to My Models to edit it.";

/// The panel of the node `item` of `info`'s tree; a point's has `pick`, for a model of the user's
/// own.
pub(super) fn panel(
    state: &AppState,
    info: &ModelInfo,
    item: Option<&openspindle_app::DesignItem>,
    pick: ActionVm,
) -> DesignPanelVm {
    use openspindle_app::DesignItem;
    let editor = Editor::of(state, info);
    let entity = |node: &NodePath, entity: Entity| {
        entity_panel(info, node, entity)
            .map_or(DesignPanelVm::Empty, |panel| DesignPanelVm::Entity(Box::new(panel)))
    };
    match item {
        Some(DesignItem::Model(path)) => {
            let node = ModelNode { editor, path: path.clone() };
            super::model_panel::panel(Some(&node), None)
                .map_or(DesignPanelVm::Empty, |panel| DesignPanelVm::Model(Box::new(panel)))
        }
        Some(DesignItem::Point { holder, id }) => {
            let key = format!("model:{}:{holder}:{id}", info.model.id);
            let model = ModelPoint { editor, holder: holder.clone(), id: id.clone(), pick: Some(pick) };
            let subject = PointSubject {
                key,
                title: String::new(),
                name: None,
                model: Some(model),
                readings: Vec::new(),
            };
            DesignPanelVm::Point(Box::new(super::point_panel::panel(subject)))
        }
        Some(DesignItem::Face { node, face }) => entity(node, Entity::Face(*face)),
        Some(DesignItem::Edge { node, edge }) => entity(node, Entity::Edge(*edge)),
        Some(DesignItem::Vertex { node, vertex }) => entity(node, Entity::Vertex(*vertex)),
        Some(DesignItem::Origin(_)) | None => DesignPanelVm::Empty,
    }
}

/// The panel of a face, an edge or a vertex of the mesh the model at `path` of `info`'s model
/// draws: what it is and its values, as the mesh's exact geometry has them, in the mesh's own
/// frame, read-only.
fn entity_panel(info: &ModelInfo, path: &NodePath, entity: Entity) -> Option<EntityVm> {
    let geometry = info.model.root.at(path)?.mesh.as_ref()?.geometry.clone()?;
    let length = |label: &str, value: f64| ReadingVm::new(label, millimetres_trimmed(value), "mm");
    let point =
        |label: &str, at: [f64; 3]| ReadingVm::new(label, at.map(millimetres_trimmed).join(", "), "mm");
    let direction = |label: &str, axis: [f64; 3]| {
        ReadingVm::new(label, axis.map(|value| format!("{:.4}", value + 0.0)).join(", "), "")
    };
    let (title, readings) = match entity {
        Entity::Face(face) => {
            let face = geometry.faces.get(face as usize)?;
            let (title, mut readings) = match face.surface {
                Surface::Plane { location, normal } => {
                    ("Plane", vec![point("Location", location), direction("Normal", normal)])
                }
                Surface::CylindricalSurface { location, axis, radius, feature } => (
                    "Cylinder",
                    vec![
                        length("Diameter", 2.0 * radius),
                        ReadingVm::new("Feature of Size", feature_label(feature), ""),
                        point("Location", location),
                        direction("Direction", axis),
                    ],
                ),
                Surface::ConicalSurface { location, axis, radius, semi_angle } => (
                    "Cone",
                    vec![
                        length("Diameter", 2.0 * radius),
                        ReadingVm::new("Half Angle", millimetres_trimmed(semi_angle.to_degrees()), "°"),
                        point("Location", location),
                        direction("Direction", axis),
                    ],
                ),
                Surface::SphericalSurface { location, radius } => {
                    ("Sphere", vec![length("Diameter", 2.0 * radius), point("Centre", location)])
                }
                Surface::ToroidalSurface { location, axis, major_radius, minor_radius } => (
                    "Torus",
                    vec![
                        length("Major Radius", major_radius),
                        length("Minor Radius", minor_radius),
                        point("Centre", location),
                        direction("Direction", axis),
                    ],
                ),
                Surface::Freeform => ("Freeform Surface", Vec::new()),
            };
            readings.push(ReadingVm::new("Area", millimetres_trimmed(face.area), "mm²"));
            (title, readings)
        }
        Entity::Edge(edge) => {
            let ends = geometry.edges.get(edge as usize)?.vertices;
            let start = *geometry.vertices.get(ends[0] as usize)?;
            let end = *geometry.vertices.get(ends[1] as usize)?;
            match geometry.edges[edge as usize].curve {
                Curve::Line => {
                    let along = vec3::minus(end, start);
                    let mut readings = vec![length("Length", vec3::length(along))];
                    if vec3::length(along) > 0.0 {
                        readings.push(direction("Direction", vec3::unit(along)));
                    }
                    readings.push(point("Start", start));
                    readings.push(point("End", end));
                    ("Line", readings)
                }
                // A whole circle starts and ends at one vertex; a trimmed one is an arc.
                Curve::Circle { location, axis, radius } => (
                    if ends[0] == ends[1] { "Circle" } else { "Arc" },
                    vec![
                        length("Diameter", 2.0 * radius),
                        point("Centre", location),
                        direction("Direction", axis),
                    ],
                ),
                Curve::Freeform => ("Freeform Curve", vec![point("Start", start), point("End", end)]),
            }
        }
        Entity::Vertex(vertex) => {
            ("Vertex", vec![point("Location", *geometry.vertices.get(vertex as usize)?)])
        }
        Entity::Point(_) | Entity::Origin => return None,
    };
    Some(EntityVm { title: title.to_owned(), readings })
}

/// A feature of size as a panel says it.
fn feature_label(feature: FeatureOfSize) -> &'static str {
    match feature {
        FeatureOfSize::Internal => "Internal",
        FeatureOfSize::External => "External",
    }
}

/// "Add Point" to the model at `path` of `info`'s model; None for a model that comes with the app.
pub(super) fn add_point(state: &AppState, info: &ModelInfo, path: &NodePath) -> Option<ActionVm> {
    let editor = Editor::of(state, info);
    (!info.bundled).then(|| editor.add_point(path))
}

/// "Copy to My Models" for `info`'s model, on its tree row; None for a model of the user's own.
pub(super) fn copy_model(state: &AppState, info: &ModelInfo) -> Option<ActionVm> {
    let copy = Command::Model(ModelCmd::Copy(info.model.id.clone()));
    info.bundled.then(|| action(state, "Copy to My Models", copy).with_icon(IconId::Copy))
}

/// What a model's tree row offers (`Editor::model_edits`).
pub(super) struct ModelEdits {
    /// None for the root.
    pub remove: Option<ActionVm>,
}

/// What the model at `path` of `info`'s model offers on its tree row; None for a model that comes
/// with the app.
pub(super) fn model_edits(state: &AppState, info: &ModelInfo, path: &NodePath) -> Option<ModelEdits> {
    let editor = Editor { locked: None, ..Editor::of(state, info) };
    (!info.bundled).then(|| editor.model_edits(path))
}

/// "Remove <point>" of the point `id` of the model at `holder` of `info`'s model; None for a model
/// that comes with the app.
pub(super) fn remove_point(
    state: &AppState,
    info: &ModelInfo,
    holder: &NodePath,
    id: &str,
    name: &str,
) -> Option<ActionVm> {
    let editor = Editor { locked: None, ..Editor::of(state, info) };
    (!info.bundled).then(|| editor.remove_point(holder, id, name))
}

/// What a model is edited with, where it is kept (the Models library, or the project): each change
/// is one `ModelEdit` of it.
pub(super) struct Editor<'a> {
    pub(super) state: &'a AppState,
    pub(super) model: &'a Model,
    pub(super) place: ModelPlace,
    /// Why its fields are refused: a model that comes with the app.
    pub(super) locked: Option<&'static str>,
}

impl<'a> Editor<'a> {
    /// The editor of `info`'s model of the Models library, refused for one that comes with the app.
    pub(super) fn of(state: &'a AppState, info: &'a ModelInfo) -> Self {
        Self {
            state,
            model: &info.model,
            place: ModelPlace::Library,
            locked: info.bundled.then_some(COPY_FIRST),
        }
    }

    /// The editor of `model`, one of the project's own (a stock's).
    pub(super) fn project(state: &'a AppState, model: &'a Model) -> Self {
        Self { state, model, place: ModelPlace::Project, locked: None }
    }
}

impl Editor<'_> {
    pub(super) fn model(&self) -> &Model {
        self.model
    }

    /// An action changing the model by `edit`, refused where the model cannot change.
    pub(super) fn edit(&self, label: impl Into<String>, edit: ModelEdit) -> ActionVm {
        action(self.state, label, self.place.edit(&self.model().id, edit)).refused_for(self.locked)
    }

    /// A row of the model's own holding `kind`: its value only for a model that comes with the
    /// app; None for such a value that is empty.
    pub(super) fn field(&self, kind: FieldKindVm) -> Option<FieldVm> {
        FieldVm::of(kind, self.locked.is_some())
    }

    fn target(&self, field: ModelField) -> ModelFieldTarget {
        ModelFieldTarget { model: self.model().id.clone(), place: self.place, field }
    }

    pub(super) fn text(&self, label: &str, value: &str, field: ModelField) -> TextFieldVm {
        TextFieldVm::new(label, value, TextTarget::Model(self.target(field))).locked(self.locked)
    }

    pub(super) fn number(&self, label: &str, value: f64, unit: &str, field: ModelField) -> NumberFieldVm {
        NumberFieldVm::new(label, Some(value), NumberTarget::Model(self.target(field)))
            .with_unit(Some(unit))
            .locked(self.locked)
    }

    /// X, Y and Z of `value`, each into `field` of its axis.
    pub(super) fn axes(
        &self,
        label: &str,
        value: [f64; 3],
        unit: &str,
        field: impl Fn(Axis) -> ModelField,
    ) -> [NumberFieldVm; 3] {
        [Axis::X, Axis::Y, Axis::Z].map(|axis| {
            let index = axis.index();
            self.number(&format!("{label} {}", axis_letter(axis)), value[index], unit, field(axis))
                .with_key(axis_letter(axis))
                .with_axis(Some(axis))
        })
    }

    /// What the model at `path` offers on its tree row: Add Point, and Remove below
    /// the root.
    fn model_edits(&self, path: &NodePath) -> ModelEdits {
        let remove = (!path.is_root()).then(|| {
            self.edit("Remove Model", ModelEdit::RemoveNode { node: path.clone() }).with_icon(IconId::Trash2)
        });
        ModelEdits { remove }
    }

    /// "Add Point" to the model at `path`: a point at its frame's origin.
    fn add_point(&self, path: &NodePath) -> ActionVm {
        self.edit("Add Point", ModelEdit::AddPoint { node: path.clone() }).with_icon(IconId::Crosshair)
    }

    /// "Remove <point>": the model at `holder` without its point `id`.
    fn remove_point(&self, holder: &NodePath, id: &str, name: &str) -> ActionVm {
        let edit = ModelEdit::RemovePoint { node: holder.clone(), id: id.to_owned() };
        self.edit(format!("Remove {name}"), edit).with_icon(IconId::Trash2)
    }
}
