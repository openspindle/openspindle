//! Reading and writing a project file: the document as STEP-NC, and an operation's
//! NC as its workplan instruction.

use std::collections::HashMap;

use openspindle_domain::machines::catalog::definition_for_setup;
use openspindle_domain::models::composition::Node;
use openspindle_domain::models::model::ModelRef;
use openspindle_domain::operations::kinds::{ResolveContext, kind_of, resolve_operation};
use openspindle_domain::operations::operation::{Operation, SourceKind};
use openspindle_domain::setup::setup::Setup;
use openspindle_domain::tools::tool::Tool;
use openspindle_nc::numbers::number_text;
use serde_json::Value;

use super::document::{PROJECT_SCHEMA_VERSION, ProjectDocument, project_payload};
use super::step_nc::{
    RestoredPayload, StepNcArchive, StepNcInstruction, StepNcWorkplan, decode_step_nc, encode_step_nc,
};
use crate::models::glb::model_id;

/// An operation's instruction: the exact NC it contributes (stored, or derived from its
/// parameters and the project's tool library `tools` for procedural kinds), or a pending entry
/// until it has NC. Opening a file documents the project as the file saved it (`saved`, the NC it
/// attaches to each instruction, by instruction id), as derived NC: a procedural kind's, a PCB
/// operation's (its travel after tool changes) or kept NC with paths suppressed.
fn instruction(
    plate: &Setup,
    operation: &Operation,
    tools: &[Tool],
    saved: Option<&HashMap<String, String>>,
) -> StepNcInstruction {
    let id = format!("{}/{}", plate.id, operation.id);
    let name = operation.name.clone();
    let derived = kind_of(operation).generated
        || operation.source.kind() == SourceKind::Pcb
        || operation.suppressed_parts.as_ref().is_some_and(|parts| !parts.is_empty());
    if let (Some(saved), true) = (saved, derived) {
        return match saved.get(&id) {
            None => StepNcInstruction::Pending { id, name },
            Some(nc) => StepNcInstruction::Source { id, name, nc: nc.clone() },
        };
    }
    // On a machine no machine definition has, nothing resolves.
    let Some(kit) = definition_for_setup(plate) else { return StepNcInstruction::Pending { id, name } };
    let context = ResolveContext { definition: kit, tools };
    match resolve_operation(operation, plate, &context) {
        Ok(resolved) => StepNcInstruction::Source { id, name, nc: resolved.nc },
        Err(_) => StepNcInstruction::Pending { id, name },
    }
}

/// One workplan per setup and one instruction per operation, in order.
fn project_archive(document: &ProjectDocument, saved: Option<&HashMap<String, String>>) -> StepNcArchive {
    StepNcArchive {
        name: document.name.clone(),
        workplans: document
            .setups
            .iter()
            .map(|plate| StepNcWorkplan {
                id: plate.id.clone(),
                name: plate.name.clone(),
                instructions: plate
                    .operations
                    .iter()
                    .map(|operation| instruction(plate, operation, &document.tools, saved))
                    .collect(),
            })
            .collect(),
    }
}

/// The document as JSON, as the payload holds it.
fn payload_of(document: &ProjectDocument) -> Result<Value, String> {
    project_payload(document)
}

/// The project as STEP-NC text, dated `now` (ms since the epoch). The document is validated
/// first, so a project that saves also opens. Fails with a user-facing message when it is
/// invalid or exceeds a limit.
pub fn encode_project(document: &ProjectDocument, now: f64) -> Result<String, String> {
    let parsed = ProjectDocument::parse(&payload_of(document)?)
        .map_err(|error| format!("Refusing to save an invalid project: {error}"))?;
    encode_step_nc(&project_archive(&parsed, None), &payload_of(&parsed)?, now)
}

/// Projects of this format are read, and no other; `saved` is the NC the file attaches to each
/// instruction. Data the schema does not recognize is refused.
fn read_payload(
    payload: Value,
    saved: &HashMap<String, String>,
) -> Result<RestoredPayload<ProjectDocument>, String> {
    let version =
        payload.as_object().and_then(|map| map.get("schemaVersion")).and_then(Value::as_f64).filter(
            |version| version.fract() == 0.0 && *version > 0.0 && *version <= 9_007_199_254_740_991.0,
        );
    let Some(schema_version) = version else {
        return Err("The project data has no valid format version.".to_owned());
    };
    let shown = number_text(schema_version);
    if schema_version > PROJECT_SCHEMA_VERSION as f64 {
        return Err(format!(
            "This project was saved by a newer version of OpenSpindle (project format {shown}). Update OpenSpindle to open it."
        ));
    }
    if schema_version < PROJECT_SCHEMA_VERSION as f64 {
        return Err(format!(
            "This project was saved by an earlier version of OpenSpindle (project format {shown}), which this version cannot open. Import its programs into a new project."
        ));
    }
    let document =
        ProjectDocument::parse(&payload).map_err(|error| format!("The project data is invalid: {error}"))?;
    let archive = project_archive(&document, Some(saved));
    Ok(RestoredPayload { value: document, archive })
}

/// Reads a STEP-NC project. An unreadable, invalid, over-limit, earlier or newer project is a
/// failure with a user-facing message.
pub fn decode_project(text: &str) -> Result<ProjectDocument, String> {
    decode_step_nc(text, read_payload).map(with_model_ids)
}

/// The project's models keyed by their meshes' SHA-256 whatever ids the file gives them, as views
/// cache decoded meshes by their ids: a file edited by hand cannot show one model's mesh for
/// another. The models drawing them follow their meshes'.
fn with_model_ids(mut document: ProjectDocument) -> ProjectDocument {
    for model in &mut document.models {
        let id = model_id(&model.glb);
        if id == model.asset.id {
            continue;
        }
        for used in &mut document.used_models {
            renamed(&mut used.root, &model.asset.id, &id);
        }
        model.asset.id = id;
    }
    document
}

/// `node` and the nodes below it drawing the project's mesh `to` where they drew `from`.
fn renamed(node: &mut Node, from: &str, to: &str) {
    if let Some(mesh) = node.mesh.as_mut().filter(|mesh| mesh.source.model_id() == Some(from)) {
        mesh.source = ModelRef::Project { id: to.to_owned() };
    }
    for child in &mut node.children {
        renamed(child, from, to);
    }
}
