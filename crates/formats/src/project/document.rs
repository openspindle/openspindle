//! The project payload: the workspace's setups, libraries and selections, the
//! models its setups' occurrences are of and the meshes they draw.

use std::collections::{BTreeMap, HashSet};

use openspindle_domain::models::composition::{Model, Node, OccurrenceSource};
pub use openspindle_domain::models::model::ProjectModel;
use openspindle_domain::models::model::{ModelId, ModelRef};
use openspindle_domain::primitives::{validate_entity_id, validate_text};
use openspindle_domain::rules::settings::validate_rule_settings;
use openspindle_domain::setup::setup::Setup;
use openspindle_domain::tools::tool::{TOOL_MODEL_BYTES, Tool, read_tool};
use openspindle_domain::workspace::project_profile::ProjectProfile;
use openspindle_domain::workspace::saved_positions::{SAVED_POSITION_LIMIT, SavedPosition};
use openspindle_domain::workspace::view_visibility::{HiddenItem, ProjectView, ViewVisibility};
use openspindle_domain::workspace::workspace::{WorkspaceProject, WorkspaceState, with_setup_models};
use openspindle_machine_contract::Invalid;
use openspindle_machine_contract::height_map::HeightMap;
use openspindle_rules::RuleSettings;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::step_nc::PROJECT_LIMITS;
use crate::base64_json::from_base64;
use crate::models::glb::validate_glb;
use crate::schema::{PathKey, SchemaError, SchemaIssue, ValuePath, read_value};

/// The project format this version writes, and the only one it reads.
pub const PROJECT_SCHEMA_VERSION: i64 = 45;

/// A saved project: the workspace's setups, libraries and selections, and the models it uses.
/// Fields in the schema's order, which is the order the payload writes them in.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProjectDocument {
    pub schema_version: i64,
    #[serde(deserialize_with = "openspindle_domain::primitives::trimmed")]
    pub name: String,
    pub profile: ProjectProfile,
    pub setups: Vec<Setup>,
    pub selected_setup_id: Option<String>,
    pub tools: Vec<Tool>,
    pub default_tool_id: Option<String>,
    /// Historic observations, keyed by the device that measured them.
    pub height_maps: BTreeMap<String, HeightMap>,
    /// How it reports its rules, and their limits.
    pub rule_settings: RuleSettings,
    /// Machine positions it keeps under a name; absent for none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub saved_positions: Vec<SavedPosition>,
    /// The models its setups' occurrences are of besides the machine definitions' (`WorkspaceState::used_models`), each
    /// drawing the meshes it saves as its own.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub used_models: Vec<Model>,
    /// Every mesh it uses (`models_in_use`), each once.
    pub models: Vec<ProjectModel>,
    /// What its 3D views show of each kind of thing.
    pub visibility: ViewVisibility,
    /// The nodes and operations its 3D views hide by their own eyes, in order; absent for none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hidden: Vec<HiddenItem>,
}

/// The models of `used` a setup's occurrences are of.
fn setup_models<'a>(plate: &Setup, used: &'a [Model]) -> Vec<&'a Model> {
    let ids: Vec<&str> = plate
        .assembly
        .occurrences()
        .into_iter()
        .filter_map(|member| match &member.model {
            OccurrenceSource::Model { id } => Some(id.as_str()),
            _ => None,
        })
        .collect();
    used.iter().filter(|model| ids.contains(&model.id.as_str())).collect()
}

/// Every mesh the models a project's setups use draw, each once, in the order met: each setup's
/// models' (`setup_models`). Bundled meshes and boxes are among them.
fn models_of<'a>(plates: impl Iterator<Item = &'a Setup>, used: &[Model]) -> Vec<ModelRef> {
    let mut meshes: Vec<ModelRef> = Vec::new();
    for model in plates.flat_map(|plate| setup_models(plate, used)) {
        for mesh in model.root.meshes() {
            if !meshes.contains(mesh) {
                meshes.push(mesh.clone());
            }
        }
    }
    meshes
}

/// Every mesh the workspace uses (`models_of`): what a saved file holds of it, the Models
/// library's as the project's own (`ModelRef::saved`).
pub fn models_in_use(state: &WorkspaceState) -> Vec<ModelRef> {
    models_of(state.setups.iter().map(|plate| &**plate), &state.used_models)
}

/// A node as a saved file has it: the Models library's meshes as the project's own.
fn saved_node(node: &Node) -> Node {
    let mut saved = node.clone();
    if let Some(mesh) = &mut saved.mesh {
        mesh.source = mesh.source.saved();
    }
    saved.children = node.children.iter().map(saved_node).collect();
    saved
}

/// The ids of the models a saved file holds: of the project's and the Models library's in use,
/// each once.
fn saved_ids(used: &[ModelRef]) -> Vec<ModelId> {
    let mut ids: Vec<ModelId> = Vec::new();
    for id in used.iter().filter_map(ModelRef::model_id) {
        if !ids.iter().any(|held| held == id) {
            ids.push(id.to_owned());
        }
    }
    ids
}

/// Whether a tool's 3D model, when it is a chosen GLB rather than a bundled path, is one valid,
/// self-contained model within its size limit; checked the same way the tool library's import
/// checks one.
fn has_valid_model(tool: &Value) -> bool {
    let Some(Value::String(model)) = tool.get("model") else { return true };
    if !model.starts_with("data:") {
        return true;
    }
    let data = model.split_once(',').map_or(model.as_str(), |(_, data)| data);
    from_base64(data).is_ok_and(|bytes| validate_glb(&bytes, TOOL_MODEL_BYTES).is_ok())
}

fn issue(message: impl Into<String>, path: ValuePath) -> SchemaIssue {
    SchemaIssue::new(message, path)
}

fn key(name: &str) -> ValuePath {
    vec![PathKey::key(name)]
}

fn duplicates<'a>(ids: impl Iterator<Item = &'a str>, path: &str, label: &str) -> Vec<SchemaIssue> {
    let mut seen = HashSet::new();
    ids.filter(|id| !seen.insert(*id))
        .map(|id| issue(format!("{label} \"{id}\" appears more than once."), key(path)))
        .collect()
}

fn dangling<'a>(
    id: Option<&str>,
    mut ids: impl Iterator<Item = &'a str>,
    path: &str,
    label: &str,
) -> Vec<SchemaIssue> {
    match id {
        Some(id) if !ids.any(|item| item == id) => {
            vec![issue(format!("The {label} is not in the project."), key(path))]
        }
        _ => Vec::new(),
    }
}

/// Ids are unique, selections exist, height maps sit under their device, and models are used.
fn consistency_issues(document: &ProjectDocument) -> Vec<SchemaIssue> {
    let plate_ids = || document.setups.iter().map(|plate| plate.id.as_str());
    let tool_ids = || document.tools.iter().map(|tool| tool.id.as_str());
    let used: HashSet<ModelId> =
        saved_ids(&models_of(document.setups.iter(), &document.used_models)).into_iter().collect();
    let mut issues = duplicates(plate_ids(), "setups", "Setup");
    issues.extend(dangling(
        document.selected_setup_id.as_deref(),
        plate_ids(),
        "selectedSetupId",
        "selected setup",
    ));
    issues.extend(duplicates(tool_ids(), "tools", "Tool"));
    issues.extend(dangling(document.default_tool_id.as_deref(), tool_ids(), "defaultToolId", "default tool"));
    for (id, map) in document.height_maps.iter() {
        if &map.device_id != id {
            issues.push(issue(
                "A height map is filed under another machine.",
                vec![PathKey::key("heightMaps"), PathKey::key(id)],
            ));
        }
    }
    issues.extend(duplicates(
        document.saved_positions.iter().map(|position| position.id.as_str()),
        "savedPositions",
        "Saved position",
    ));
    issues.extend(duplicates(document.models.iter().map(|model| model.asset.id.as_str()), "models", "Model"));
    for model in &document.models {
        if !used.contains(&model.asset.id) {
            issues.push(issue(format!("Nothing uses the model \"{}\".", model.asset.name), key("models")));
        }
    }
    let held = |mesh: &ModelRef| {
        mesh.model_id().is_none_or(|id| document.models.iter().any(|model| model.asset.id == id))
    };
    for model in &document.used_models {
        if !model.root.meshes().into_iter().all(held) {
            issues.push(issue(
                format!("The model \"{}\" is not in the project.", model.name),
                key("usedModels"),
            ));
        }
    }
    issues
}

/// The first problem of each kind of value, at its path.
fn checked(issues: &mut Vec<SchemaIssue>, path: ValuePath, result: Result<(), Invalid>) {
    if let Err(invalid) = result {
        issues.push(issue(invalid.0, path));
    }
}

fn at(name: &str, index: usize) -> ValuePath {
    vec![PathKey::key(name), PathKey::Index(index)]
}

impl ProjectDocument {
    /// The schema's checks on a read document: its fields' own, its limits, and that its
    /// libraries, selections and models are consistent with each other. Tools are checked as
    /// they are read (`parse`).
    pub fn issues(&self) -> Vec<SchemaIssue> {
        let mut issues = Vec::new();
        if self.schema_version != PROJECT_SCHEMA_VERSION {
            issues.push(issue(
                format!("Invalid input: expected {PROJECT_SCHEMA_VERSION}"),
                key("schemaVersion"),
            ));
        }
        checked(&mut issues, key("name"), validate_text(&self.name));
        checked(&mut issues, key("profile"), self.profile.validate());
        let limit = |issues: &mut Vec<SchemaIssue>, name: &str, count: usize, max: usize| {
            if count > max {
                issues.push(issue(format!("Too big: expected array to have <={max} items"), key(name)));
            }
        };
        limit(&mut issues, "setups", self.setups.len(), PROJECT_LIMITS.setups);
        for (index, plate) in self.setups.iter().enumerate() {
            checked(&mut issues, at("setups", index), plate.validate());
        }
        if let Some(id) = &self.selected_setup_id {
            checked(&mut issues, key("selectedSetupId"), validate_entity_id(id));
        }
        limit(&mut issues, "tools", self.tools.len(), PROJECT_LIMITS.tools);
        if self.default_tool_id.as_deref() == Some("") {
            issues.push(issue("Too small: expected string to have >=1 characters", key("defaultToolId")));
        }
        for (id, map) in self.height_maps.iter() {
            if !map.is_consistent() {
                issues.push(issue(
                    "Height map dimensions are inconsistent.",
                    vec![PathKey::key("heightMaps"), PathKey::key(id)],
                ));
            }
        }
        if self.height_maps.len() > PROJECT_LIMITS.height_maps {
            issues.push(issue(
                format!("A project holds at most {} height maps.", PROJECT_LIMITS.height_maps),
                key("heightMaps"),
            ));
        }
        checked(&mut issues, key("ruleSettings"), validate_rule_settings(&self.rule_settings));
        limit(&mut issues, "savedPositions", self.saved_positions.len(), SAVED_POSITION_LIMIT);
        for (index, position) in self.saved_positions.iter().enumerate() {
            checked(&mut issues, at("savedPositions", index), position.validate());
        }
        limit(&mut issues, "usedModels", self.used_models.len(), PROJECT_LIMITS.models);
        for (index, model) in self.used_models.iter().enumerate() {
            checked(&mut issues, at("usedModels", index), model.validate());
        }
        limit(&mut issues, "models", self.models.len(), PROJECT_LIMITS.models);
        for (index, model) in self.models.iter().enumerate() {
            checked(&mut issues, at("models", index), model.validate());
        }
        // zod refines the whole document only once its fields have passed.
        if issues.is_empty() {
            issues = consistency_issues(self);
        }
        issues
    }

    pub fn validate(&self) -> Result<(), Invalid> {
        match self.issues().into_iter().next() {
            Some(issue) => Err(Invalid::new(issue.message)),
            None => Ok(()),
        }
    }

    /// `ProjectDocumentSchema.safeParse`: reads a payload of the current format and checks it.
    pub fn parse(value: &Value) -> Result<ProjectDocument, SchemaError> {
        let mut issues = Vec::new();
        if let Some(Value::Array(tools)) = value.get("tools") {
            for (index, tool) in tools.iter().enumerate() {
                if read_tool(tool).is_err() {
                    issues.push(issue("Invalid tool.", at("tools", index)));
                } else if !has_valid_model(tool) {
                    issues.push(issue("Its 3D model is unreadable.", at("tools", index)));
                }
            }
        }
        let document: ProjectDocument = read_value(value)?;
        if !issues.is_empty() {
            return Err(SchemaError { issues });
        }
        let issues = document.issues();
        if issues.is_empty() { Ok(document) } else { Err(SchemaError { issues }) }
    }
}

/// The payload a document saves as.
pub fn project_payload(document: &ProjectDocument) -> Result<Value, String> {
    serde_json::to_value(document).map_err(|error| error.to_string())
}

/// The project a workspace saves, self-contained: the models its setups use, their meshes the
/// project's own (`ModelRef::saved`), and every mesh it uses (`models_in_use`), the project's
/// from `state.models` and the Models library's from `library` (their uploaded files left out). A
/// mesh in neither is left out: `missing` names those.
pub fn project_document(
    state: &WorkspaceState,
    library: &[ProjectModel],
    view: ProjectView,
) -> ProjectDocument {
    project_document_with(state, library, view).0
}

/// `project_document`, and the models in use it found in neither the project nor `library`.
pub fn project_document_with(
    state: &WorkspaceState,
    library: &[ProjectModel],
    view: ProjectView,
) -> (ProjectDocument, Vec<ModelId>) {
    let mut models = Vec::new();
    let mut missing = Vec::new();
    for id in saved_ids(&models_in_use(state)) {
        let found = state.models.get(&id).or_else(|| library.iter().find(|model| model.asset.id == id));
        match found {
            Some(model) => {
                let mut saved = model.clone();
                saved.asset.source = None;
                models.push(saved);
            }
            None => missing.push(id),
        }
    }
    let plates: Vec<Setup> = state.setups.iter().map(|plate| (**plate).clone()).collect();
    let used_models = state
        .used_models
        .iter()
        .filter(|model| {
            plates.iter().any(|plate| setup_models(plate, std::slice::from_ref(*model)).len() == 1)
        })
        .map(|model| Model { root: saved_node(&model.root), ..model.clone() })
        .collect();
    (project_document_of(state, plates, used_models, models, view), missing)
}

fn project_document_of(
    state: &WorkspaceState,
    plates: Vec<Setup>,
    used_models: Vec<Model>,
    models: Vec<ProjectModel>,
    view: ProjectView,
) -> ProjectDocument {
    let ProjectView { visibility, mut hidden } = view;
    hidden.sort();
    hidden.dedup();
    ProjectDocument {
        schema_version: PROJECT_SCHEMA_VERSION,
        name: state.project.name.clone(),
        profile: state.project.profile.clone(),
        setups: plates,
        selected_setup_id: state.selected_setup_id.clone(),
        tools: state.tools.to_vec(),
        default_tool_id: state.default_tool_id.clone(),
        height_maps: state.height_maps.clone(),
        rule_settings: state.rule_settings.clone(),
        saved_positions: state.saved_positions.iter().map(|position| (**position).clone()).collect(),
        used_models,
        models,
        visibility,
        hidden,
    }
}

/// The workspace an opened project becomes, each setup holding the models its occurrences are of
/// (`with_setup_models`); `file_name` is the file it was opened from.
pub fn project_workspace(document: ProjectDocument, file_name: &str) -> WorkspaceState {
    let ProjectDocument {
        name,
        profile,
        setups: plates,
        selected_setup_id: selected_plate_id,
        tools,
        default_tool_id,
        height_maps,
        rule_settings,
        saved_positions,
        used_models,
        models,
        ..
    } = document;
    let models: BTreeMap<ModelId, ProjectModel> =
        models.into_iter().map(|model| (model.asset.id.clone(), model)).collect();
    with_setup_models(WorkspaceState {
        setups: plates.into_iter().map(std::sync::Arc::new).collect(),
        selected_setup_id: selected_plate_id,
        tools: std::sync::Arc::new(tools),
        default_tool_id,
        project: WorkspaceProject { name, file_name: file_name.to_owned(), profile },
        models,
        height_maps,
        rule_settings,
        saved_positions: saved_positions.into_iter().map(std::sync::Arc::new).collect(),
        used_models: std::sync::Arc::new(used_models),
    })
}
