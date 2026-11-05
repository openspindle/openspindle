//! Selecting in the 3D views, as each view does it plainly: what its Selection Filters let a
//! click select, the face, edge or vertex selected, and what the corner says of it. A purpose's
//! selecting is `picking`'s, on the same view model.

use openspindle_app::{AppState, SelectionFilter};
use openspindle_ports::Axis;
use openspindle_ports::composition::{Curve, Entity, Surface};
use openspindle_scene::{PickId, Scene};

use crate::format::measurement;
use crate::scene_build::{SceneMemo, ScenePick, ScenePicks};
use crate::vm::{
    BodyVm, PickTable, ReadingLead, ReadingVm, SelectKinds, SelectedVm, SelectionReadoutVm, SelectionVm,
};

/// Plain selection in a view filtered by `filter`: wholes as the pick table has them, and faces,
/// edges and vertices as the filter lets them.
pub(super) fn kinds(filter: SelectionFilter) -> SelectKinds {
    SelectKinds {
        whole: true,
        faces: filter.faces,
        edges: filter.edges,
        vertices: filter.vertices,
        points: false,
    }
}

/// The project's view's plain selection: the face, edge or vertex selected
/// (`PrepareView::entity`), stroked and read in the corner in its setup's table coordinates.
pub(super) fn project(
    state: &AppState,
    memo: &SceneMemo,
    scene: &Scene,
    picks: &PickTable,
    filter: SelectionFilter,
) -> SelectionVm {
    let mut selection = SelectionVm::select(kinds(filter));
    let Some(entity) = &state.prepare.entity else { return selection };
    let scene_picks: std::sync::Arc<ScenePicks> = memo.picks();
    let node = entity.entity.node_ref();
    let Some(pick) = scene_picks.id(&ScenePick::Node { setup: entity.setup.clone(), node }) else {
        return selection;
    };
    let outline = &state.workspace.outline;
    let index = outline.setups.iter().position(|plate| plate.id == entity.setup);
    let Some(root) = index.and_then(|index| memo.layout().get(index)).map(|placed| placed.root) else {
        return selection;
    };
    let Some(body) = picks.get(pick).and_then(|entry| entry.body.as_ref()) else { return selection };
    selection.readout = readout(body, &entity.entity.entity, scene, pick, &|at| root.local(at));
    selection.selected = Some(SelectedVm { pick, entity: entity.entity.entity.clone() });
    selection
}

/// A model's document's view's plain selection: the face, edge or vertex `selected` of the model
/// picked so, read in the corner in the model's frame.
pub(super) fn design(
    filter: SelectionFilter,
    scene: &Scene,
    picks: &PickTable,
    selected: Option<(PickId, Entity)>,
) -> SelectionVm {
    let mut selection = SelectionVm::select(kinds(filter));
    if let Some((pick, entity)) = selected
        && let Some(body) = picks.get(pick).and_then(|entry| entry.body.as_ref())
    {
        selection.readout = readout(body, &entity, scene, pick, &|at| at);
        selection.selected = Some(SelectedVm { pick, entity });
    }
    selection
}

/// What the corner says of `entity` of `body` (the solid picked `pick`'s): a face's area (and a
/// cylinder's or a sphere's diameter), an edge's length (and a circle's diameter), a vertex's
/// X, Y and Z where `view` puts the scene's points. None for a named point or the Origin.
fn readout(
    body: &BodyVm,
    entity: &Entity,
    scene: &Scene,
    pick: PickId,
    view: &dyn Fn([f64; 3]) -> [f64; 3],
) -> Option<SelectionReadoutVm> {
    let geometry = &body.geometry;
    let mm = |label: &str, value: f64| ReadingVm::new(label, measurement(value), "mm");
    let (title, readings) = match entity {
        Entity::Face(face) => {
            let face = geometry.faces.get(*face as usize)?;
            let mut readings = vec![ReadingVm::new("Area", measurement(face.area), "mm²")];
            match face.surface {
                Surface::CylindricalSurface { radius, .. } | Surface::SphericalSurface { radius, .. } => {
                    readings.push(mm("Diameter", 2.0 * radius));
                }
                _ => {}
            }
            ("Face", readings)
        }
        Entity::Edge(index) => {
            let edge = geometry.edges.get(*index as usize)?;
            // A point of an arc away from its ends, as its mesh draws it, in the body's frame.
            let solid = scene.solids.iter().find(|solid| solid.pick == Some(pick));
            let through = solid.and_then(|solid| {
                let middle = solid.mesh.as_ref()?.edge_middle(*index)?;
                let at = solid.placement.transform_point3(glam::Vec3::from_array(middle));
                Some(body.frame.local(at.to_array().map(f64::from)))
            });
            let mut readings: Vec<ReadingVm> = geometry
                .edge_length(*index, through)
                .map(|length| mm("Length", length))
                .into_iter()
                .collect();
            if let Curve::Circle { radius, .. } = edge.curve {
                readings.push(mm("Diameter", 2.0 * radius));
            }
            ("Edge", readings)
        }
        Entity::Vertex(vertex) => {
            let at = *geometry.vertices.get(*vertex as usize)?;
            let [x, y, z] = view(body.frame.apply(at));
            let axis = |axis: Axis, value: f64| {
                ReadingVm::new("", measurement(value), "mm").with_lead(ReadingLead::Axis(axis))
            };
            ("Vertex", vec![axis(Axis::X, x), axis(Axis::Y, y), axis(Axis::Z, z)])
        }
        Entity::Point(_) | Entity::Origin => return None,
    };
    Some(SelectionReadoutVm { title: title.to_owned(), readings })
}
