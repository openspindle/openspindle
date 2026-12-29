//! The models store (`host::models`) behind the models port: the user's models, which uploads,
//! fixtures sent from Fusion and fixtures made by hand are all of, and the meshes they draw.
//! A user adds models from STEP files, read once into exact faces and a mesh naming them; a GLB
//! comes only from Fusion and is kept as its own mesh. The asset either makes is
//! `formats::models::glb::asset_of`'s.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use openspindle_cad::{Part, StepModel};
use openspindle_domain::geometry::rotation::Frame3;
use openspindle_domain::models::composition::{Category, MeshSource, Model, Node, NodeId};
use openspindle_domain::models::geometry::Geometry;
use openspindle_domain::models::library::StoredModel;
use openspindle_domain::models::library::{asset_mesh, definition_models};
use openspindle_domain::models::model::{
    BoundingBox, MODEL_LIMITS, ModelAsset, ModelRef as DomainRef, ProjectModel, SourceFile, bounds_in,
    box_corners, points_bounds,
};
use openspindle_domain::models::naming::model_key;
use openspindle_domain::primitives::new_id;
use openspindle_formats::models::glb::{GlbOptions, GlbRun, MeshInput, asset_of, write_glb_edged};
use openspindle_host::models::{ModelEntry, ModelStore, library_meshes};
use openspindle_host::text::{normalize_text, sha256_hex};
use openspindle_ports::host::{
    FusionTree, MeshSize, ModelAssetInfo, ModelFormat, ModelInfo, ModelSourceInfo, NewModel,
};
use openspindle_ports::{BoxFuture, HostError};

/// The models store in the data folder (`<user data>/models`). Clones share it.
#[derive(Clone)]
pub struct HostModels {
    store: Arc<ModelStore>,
}

impl HostModels {
    pub fn new(user_data: &Path) -> Self {
        Self { store: Arc::new(ModelStore::new(user_data)) }
    }

    /// Mesh `id` (GLB); None when the store has no mesh of that id.
    pub async fn mesh(&self, id: &str) -> Result<Option<Arc<[u8]>>, HostError> {
        Ok(self.store.mesh(id).await.map_err(|error| io(&error))?.map(Arc::from))
    }

    /// Mesh `id` as a project keeps it: its asset, without the uploaded file, and its mesh; None
    /// when the store has no mesh of that id.
    pub async fn project_model(&self, id: &str) -> Result<Option<ProjectModel>, HostError> {
        let Some(asset) = self.store.asset(id).await.map_err(|error| io(&error))? else { return Ok(None) };
        let Some(glb) = self.mesh(id).await? else { return Ok(None) };
        Ok(Some(ProjectModel { asset: ModelAsset { source: None, ..asset }, glb }))
    }

    /// A model as the ports list it.
    async fn info(&self, model: &Model, bundled: bool) -> Result<ModelInfo, HostError> {
        let mut triangles = 0;
        let mut appearance = None;
        for id in library_meshes(model) {
            let Some(asset) = self.store.asset(&id).await.map_err(|error| io(&error))? else { continue };
            triangles += asset.mesh.triangles.max(0) as u64;
            appearance = appearance.or(asset.appearance.map(|appearance| appearance.color));
        }
        // An upload is a model of its one mesh: the file it came from is the model's.
        let source = match (&model.root.mesh, model.root.children.is_empty()) {
            (Some(mesh), true) => match &mesh.source {
                DomainRef::Library { id } => self
                    .store
                    .asset(id)
                    .await
                    .map_err(|error| io(&error))?
                    .and_then(|asset| asset.source)
                    .map(|source| source_info(&source)),
                _ => None,
            },
            _ => None,
        };
        let drawn = model.root.meshes().into_iter().find(|mesh| !matches!(mesh, DomainRef::Box { .. }));
        Ok(ModelInfo {
            id: model.id.clone(),
            name: model.name.clone(),
            key: model_key(&model.name),
            categories: model.categories.iter().copied().collect(),
            bundled,
            drawn: drawn.cloned(),
            bounds: model_bounds(&model.root),
            source,
            triangles,
            appearance,
            model: model.clone(),
        })
    }
}

impl openspindle_ports::ModelsPort for HostModels {
    fn meshes(&self) -> BoxFuture<'_, Result<Vec<ModelAssetInfo>, HostError>> {
        Box::pin(async move {
            let assets = self.store.assets().await.map_err(|error| io(&error))?;
            Ok(assets.iter().map(asset_info).collect())
        })
    }

    fn add_mesh(&self, model: NewModel) -> BoxFuture<'_, Result<MeshSource, HostError>> {
        Box::pin(async move {
            let entry = upload_entry(model).await?;
            self.store.add_mesh(entry).await.map(|asset| asset_mesh(&asset)).map_err(HostError::Refused)
        })
    }

    fn list(&self) -> BoxFuture<'_, Result<Vec<ModelInfo>, HostError>> {
        Box::pin(async move {
            let library = self.store.library().await.map_err(|error| io(&error))?;
            let mut listed = Vec::with_capacity(library.models.len() + definition_models().len());
            for model in &library.models {
                listed.push(self.info(model, false).await?);
            }
            for model in definition_models() {
                listed.push(self.info(model, true).await?);
            }
            Ok(listed)
        })
    }

    fn upload(&self, model: NewModel) -> BoxFuture<'_, Result<ModelInfo, HostError>> {
        Box::pin(async move {
            let name = model.name.clone();
            match added(model).await? {
                Added::Part(entry) => {
                    let stored = self.store.upload(entry).await.map_err(HostError::Refused)?;
                    self.info(&stored.model, false).await
                }
                Added::Assembly { parts, step } => {
                    let mut assets = Vec::with_capacity(parts.len());
                    for (entry, part) in parts.into_iter().zip(&step.parts) {
                        let asset =
                            match entry {
                                Some(entry) => Some(self.store.add_mesh(entry).await.map_err(|error| {
                                    HostError::Refused(format!("{}: {error}", part.name))
                                })?),
                                None => None,
                            };
                        assets.push(asset);
                    }
                    let stored = StoredModel { model: assembly_model(&name, &step, &assets) };
                    self.store.put(stored.clone()).await.map_err(HostError::Refused)?;
                    self.info(&stored.model, false).await
                }
            }
        })
    }

    fn tag(&self, id: String, category: Category, on: bool) -> BoxFuture<'_, Result<ModelInfo, HostError>> {
        Box::pin(async move {
            let stored = self.store.tag(&id, category, on).await.map_err(HostError::Refused)?;
            self.info(&stored.model, false).await
        })
    }

    fn put(&self, model: Model) -> BoxFuture<'_, Result<ModelInfo, HostError>> {
        Box::pin(async move {
            let stored = StoredModel { model };
            self.store.put(stored.clone()).await.map_err(HostError::Refused)?;
            self.info(&stored.model, false).await
        })
    }

    fn remove(&self, id: String) -> BoxFuture<'_, Result<(), HostError>> {
        Box::pin(async move { self.store.remove(&id).await.map_err(HostError::Refused) })
    }

    fn keep_sent(&self, tree: FusionTree) -> BoxFuture<'_, Result<ModelInfo, HostError>> {
        Box::pin(async move {
            let FusionTree { name, mut root, meshes: glbs, .. } = tree;
            let mut meshes = Vec::with_capacity(glbs.len());
            for (path, sent) in glbs {
                let part = root.at(&path).map_or(name.as_str(), |node| node.name.as_str());
                let upload = NewModel {
                    name: format!("{name} · {part}"),
                    file_name: format!("{part}.glb"),
                    format: ModelFormat::Glb,
                    bytes: sent.glb,
                };
                let entry = sent_entry(upload).await?;
                let asset = self
                    .store
                    .add_mesh(entry)
                    .await
                    .map_err(|error| HostError::Refused(format!("{part}: {error}")))?;
                let mesh = MeshSource {
                    source: DomainRef::Library { id: asset.id.clone() },
                    frame: Frame3::IDENTITY,
                    bounding_box: asset.bounding_box,
                    collision_boxes: asset.collision_boxes,
                    // Its exact geometry, where Fusion's STEP held it: its mesh names its faces.
                    geometry: sent.geometry,
                };
                meshes.push((path, mesh));
            }
            // The design as a model of the library tagged Fixture, each node drawing its mesh.
            let id = new_id();
            root.id = NodeId::new(&id);
            for (path, mesh) in meshes {
                let node = root.at_mut(&path).ok_or_else(|| {
                    HostError::Refused(format!("{name}: a mesh is of a part the design has not."))
                })?;
                node.mesh = Some(mesh);
            }
            let model = Model {
                id,
                name: name.clone(),
                categories: [Category::Fixture].into(),
                root,
                materials: Vec::new(),
                appearance: None,
                physical_material: None,
                fusion_document: None,
                definition: None,
            };
            model.validate().map_err(|invalid| HostError::Refused(invalid.to_string()))?;
            let stored = self.store.put_sent(model).await.map_err(HostError::Refused)?;
            self.info(&stored.model, false).await
        })
    }
}

fn io(error: &std::io::Error) -> HostError {
    HostError::Format(error.to_string())
}

/// The box a model's meshes fill, in its root's frame; None when it draws nothing.
fn model_bounds(root: &Node) -> Option<BoundingBox> {
    fn walk(node: &Node, parent: &Frame3, corners: &mut Vec<[f64; 3]>) {
        let frame = parent.compose(&node.transform);
        if let Some(mesh) = &node.mesh {
            corners.extend(box_corners(&bounds_in(&mesh.bounding_box, &frame)));
        }
        for child in &node.children {
            walk(child, &frame, corners);
        }
    }
    let mut corners = Vec::new();
    walk(root, &Frame3::IDENTITY, &mut corners);
    (!corners.is_empty()).then(|| points_bounds(&corners))
}

fn step_only(model: &NewModel) -> Result<(), HostError> {
    match model.format {
        ModelFormat::Step => Ok(()),
        ModelFormat::Glb => Err(HostError::Refused("Choose a STEP file (.step, .stp).".to_owned())),
    }
}

/// The stored entry of a STEP file the user added as one mesh (`step_entry`), on a worker thread.
async fn upload_entry(model: NewModel) -> Result<ModelEntry, HostError> {
    step_only(&model)?;
    tokio::task::spawn_blocking(move || step_entry(&model))
        .await
        .map_err(|error| HostError::Format(error.to_string()))?
}

/// What a STEP file the user added becomes: one mesh (its source the file) where it is one part,
/// else a mesh per part and the tree of their occurrences.
enum Added {
    Part(ModelEntry),
    /// Each part's mesh, None for one that draws nothing.
    Assembly {
        parts: Vec<Option<ModelEntry>>,
        step: StepModel,
    },
}

/// A STEP file read for the library (`Added`), on a worker thread.
async fn added(model: NewModel) -> Result<Added, HostError> {
    step_only(&model)?;
    tokio::task::spawn_blocking(move || {
        let step = read_step_file(&model.bytes).map_err(HostError::Refused)?;
        match step.single() {
            Some(part) => {
                let (asset, glb) = part_model(&model.name, part).map_err(HostError::Refused)?;
                step_kept(&model, asset, glb).map(Added::Part)
            }
            None => {
                let mut parts = Vec::with_capacity(step.parts.len());
                for part in &step.parts {
                    // A part with no surface (construction geometry alone) draws nothing.
                    if part.runs.iter().all(|run| run.indices.is_empty()) {
                        parts.push(None);
                        continue;
                    }
                    let name = match part.name.is_empty() {
                        true => model.name.clone(),
                        false => part.name.clone(),
                    };
                    let (asset, glb) = part_model(&name, part).map_err(HostError::Refused)?;
                    let record =
                        serde_json::to_value(asset).map_err(|error| HostError::Format(error.to_string()))?;
                    parts.push(Some(ModelEntry { record, mesh: glb, source: None }));
                }
                Ok(Added::Assembly { parts, step })
            }
        }
    })
    .await
    .map_err(|error| HostError::Format(error.to_string()))?
}

/// A STEP assembly as a model of the library: a node per occurrence, mounted where the file has
/// it, each part's drawing its stored mesh; one root, or a root holding the file's roots.
fn assembly_model(name: &str, step: &StepModel, assets: &[Option<ModelAsset>]) -> Model {
    // Each part's geometry once, shared by its occurrences.
    let geometry: Vec<Option<Arc<Geometry>>> =
        assets.iter().map(|asset| asset.as_ref()?.geometry.clone().map(Arc::from)).collect();
    let mut nodes: Vec<Node> = step
        .occurrences
        .iter()
        .enumerate()
        .map(|(index, occurrence)| {
            let name = match occurrence.name.is_empty() {
                true => format!("Part {}", index + 1),
                false => occurrence.name.clone(),
            };
            let mesh = occurrence.part.and_then(|part| Some((part, assets.get(part)?.as_ref()?))).map(
                |(part, asset)| MeshSource {
                    source: DomainRef::Library { id: asset.id.clone() },
                    frame: Frame3::IDENTITY,
                    bounding_box: asset.bounding_box,
                    collision_boxes: asset.collision_boxes.clone(),
                    geometry: geometry.get(part).cloned().flatten(),
                },
            );
            Node { mesh, transform: occurrence.frame, ..Node::empty(&format!("part-{}", index + 1), &name) }
        })
        .collect();
    // Children into their parents, the last first, so each is whole when it moves.
    let mut roots = Vec::new();
    for index in (0..nodes.len()).rev() {
        let node = std::mem::replace(&mut nodes[index], Node::empty("", ""));
        match step.occurrences[index].parent {
            Some(parent) if parent < index => nodes[parent].children.insert(0, node),
            _ => roots.insert(0, node),
        }
    }
    let id = new_id();
    let root = match <[Node; 1]>::try_from(roots) {
        Ok([only]) => Node { id: NodeId::new(&id), transform: Frame3::IDENTITY, ..only },
        Err(roots) => Node { children: roots, ..Node::empty(&id, name) },
    };
    Model {
        id,
        name: name.to_owned(),
        categories: BTreeSet::new(),
        root,
        materials: Vec::new(),
        appearance: None,
        physical_material: None,
        fusion_document: None,
        definition: None,
    }
}

/// The stored entry of a GLB Fusion sent (`glb_entry`), on a worker thread.
async fn sent_entry(model: NewModel) -> Result<ModelEntry, HostError> {
    tokio::task::spawn_blocking(move || glb_entry(&model))
        .await
        .map_err(|error| HostError::Format(error.to_string()))?
}

fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_millis() as i64)
}

/// A file name as the user gave it, else `{name}.{extension}`.
fn file_name_of(model: &NewModel, name: &str, extension: &str) -> String {
    match normalize_text(&model.file_name) {
        file_name if file_name.is_empty() => format!("{name}.{extension}"),
        file_name => file_name,
    }
}

/// A STEP file read by OpenCASCADE (`openspindle_cad`); why not when it is too large or does not
/// read.
fn read_step_file(step: &[u8]) -> Result<StepModel, String> {
    if step.len() as i64 > MODEL_LIMITS.source_bytes {
        return Err(format!("STEP files must be {} MB or smaller.", MODEL_LIMITS.source_bytes >> 20));
    }
    openspindle_cad::read_step(step)
}

/// A part as a mesh of the store: its exact geometry and a GLB whose vertices name their face,
/// measured as the Models library takes a model (`asset_of`), named `name`, without a source
/// file. Else why not.
pub(crate) fn part_model(name: &str, part: &Part) -> Result<(ModelAsset, Vec<u8>), String> {
    let runs: Vec<GlbRun> = part
        .runs
        .iter()
        .map(|run| GlbRun {
            mesh: MeshInput {
                positions: run.positions.clone(),
                normals: run.normals.clone(),
                indices: run.indices.clone(),
                faces: run.faces.clone(),
            },
            color: run.color,
            body: 0,
        })
        .collect();
    let options =
        GlbOptions { name: name.to_owned(), generator: "OpenSpindle".to_owned(), ..Default::default() };
    let glb = write_glb_edged(&runs, &part.edge_lines, &options)?;
    let asset = asset_of(name, &glb, now_ms())?;
    Ok((ModelAsset { geometry: Some(Box::new(part.geometry.clone())), ..asset }, glb))
}

/// A STEP file as one mesh (an assembly flattened where its tree places its parts), named `name`,
/// without a source file: a node's mesh or a setup's part.
pub fn step_model(name: &str, step: &[u8]) -> Result<(ModelAsset, Vec<u8>), String> {
    let read = read_step_file(step)?;
    match read.single() {
        Some(part) => part_model(name, part),
        None => part_model(name, &read.flattened(name)),
    }
}

/// A STEP file as one stored mesh (`step_model`), the file kept as its source.
fn step_entry(model: &NewModel) -> Result<ModelEntry, HostError> {
    let (asset, glb) = step_model(&model.name, &model.bytes).map_err(HostError::Refused)?;
    step_kept(model, asset, glb)
}

/// The stored entry of a STEP file's mesh, the file kept as its source.
fn step_kept(model: &NewModel, asset: ModelAsset, glb: Vec<u8>) -> Result<ModelEntry, HostError> {
    let source = SourceFile {
        format: ModelFormat::Step,
        file_name: file_name_of(model, &asset.name, "step"),
        bytes: model.bytes.len() as i64,
        sha256: sha256_hex(&model.bytes),
    };
    let record = serde_json::to_value(ModelAsset { source: Some(source), ..asset })
        .map_err(|error| HostError::Format(error.to_string()))?;
    Ok(ModelEntry { record, mesh: glb, source: Some(model.bytes.to_vec()) })
}

/// A GLB Fusion sent as a stored entry (`importModel`): its asset (`asset_of`), kept once as its
/// own mesh, which is also its source.
fn glb_entry(model: &NewModel) -> Result<ModelEntry, HostError> {
    let refused = |message: String| HostError::Refused(message);
    let bytes = &model.bytes;
    let asset = asset_of(&model.name, bytes, now_ms()).map_err(refused)?;
    let source = SourceFile {
        format: ModelFormat::Glb,
        file_name: file_name_of(model, &asset.name, "glb"),
        bytes: bytes.len() as i64,
        sha256: asset.id.clone(),
    };
    let record = serde_json::to_value(ModelAsset { source: Some(source), ..asset })
        .map_err(|error| HostError::Format(error.to_string()))?;
    Ok(ModelEntry { record, mesh: bytes.to_vec(), source: Some(bytes.to_vec()) })
}

fn source_info(source: &SourceFile) -> ModelSourceInfo {
    ModelSourceInfo {
        format: source.format,
        file_name: source.file_name.clone(),
        bytes: source.bytes.max(0) as u64,
        sha256: source.sha256.clone(),
    }
}

/// A domain asset as the ports show it.
fn asset_info(asset: &ModelAsset) -> ModelAssetInfo {
    ModelAssetInfo {
        id: asset.id.clone(),
        name: asset.name.clone(),
        source: asset.source.as_ref().map(source_info),
        mesh: MeshSize {
            bytes: asset.mesh.bytes.max(0) as u64,
            triangles: asset.mesh.triangles.max(0) as u64,
        },
        bounds: asset.bounding_box,
        added_at: asset.added_at.max(0) as u64,
        appearance: asset.appearance.as_ref().map(|appearance| appearance.color.clone()),
        bodies: asset.collision_boxes.clone(),
    }
}
