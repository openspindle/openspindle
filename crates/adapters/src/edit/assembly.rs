//! Setup edits: the `setup.setup` patch, the project's stock, the setup's part, the machine's
//! anchors and work offset the setups follow, and the height maps the project keeps.

use std::sync::Arc;

use openspindle_domain::geometry::rotation::Frame3;
use openspindle_domain::models::composition::{MeshSource, Model, Node};
use openspindle_domain::models::model::{ModelRef, ProjectModel};
use openspindle_domain::primitives::normalize_text;
use openspindle_domain::workspace::workspace::WorkspaceCommand;
use openspindle_ports::{Edit, PartModel, Refusal};

use super::domain;
use crate::host::models::step_model;

pub(super) fn command(edit: &Edit) -> Option<Result<WorkspaceCommand, Refusal>> {
    Some(match edit {
        Edit::SetupAssists { setup: plate, patch } => domain(patch, "setup change")
            .map(|patch| WorkspaceCommand::SetupAssists { setup_id: plate.0.clone(), patch }),
        Edit::SetupStockRemove { setup: plate } => {
            Ok(WorkspaceCommand::SetupStockRemove { setup_id: plate.0.clone() })
        }
        Edit::ProjectModel { model, edit } => {
            Ok(WorkspaceCommand::ProjectModel { model: model.clone(), edit: edit.as_ref().clone() })
        }
        Edit::SetupPart { setup: plate, model: None } => {
            Ok(WorkspaceCommand::SetupPart { setup_id: plate.0.clone(), part: None, meshes: Vec::new() })
        }
        Edit::SetupPart { setup: plate, model: Some(model) } => part_of_model(model).map(|(part, mesh)| {
            WorkspaceCommand::SetupPartModel { setup_id: plate.0.clone(), part, meshes: vec![mesh] }
        }),
        Edit::ToolSetterFollow { device, reading } => {
            Ok(WorkspaceCommand::ToolSetterSync { device_id: device.clone(), reading: *reading })
        }
        Edit::AnchorsFollow { device, read } => {
            Ok(WorkspaceCommand::AnchorsSync { device_id: device.clone(), read: read.clone() })
        }
        Edit::HeightMapStore { map } => Ok(WorkspaceCommand::HeightMapStore { map: map.clone() }),
        _ => return None,
    })
}

/// The part a model the user gave makes, and its mesh, one of the project's from now: its STEP
/// file read as the Models library reads one (`step_model`), in its own coordinates, named after
/// it ("Part" without a name); its model one model drawing that mesh.
fn part_of_model(model: &PartModel) -> Result<(Model, ProjectModel), Refusal> {
    let name = match normalize_text(&model.name) {
        name if name.is_empty() => "Part".to_owned(),
        name => name,
    };
    let (asset, glb) = step_model(&name, &model.step).map_err(Refusal::new)?;
    let mesh = MeshSource {
        source: ModelRef::Project { id: asset.id.clone() },
        frame: Frame3::IDENTITY,
        bounding_box: asset.bounding_box,
        collision_boxes: asset.collision_boxes.clone(),
        geometry: asset.geometry.clone().map(Arc::from),
    };
    let part_model = Model {
        id: asset.id.clone(),
        name: name.clone(),
        categories: Default::default(),
        root: Node { mesh: Some(mesh), ..Node::empty(&asset.id, &name) },
        materials: Vec::new(),
        appearance: None,
        physical_material: None,
        fusion_document: None,
        definition: None,
    };
    Ok((part_model, ProjectModel { asset, glb: glb.into() }))
}
