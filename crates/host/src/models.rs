//! The models store: the user's models (`composition::Model`, each a record with its categories)
//! and the meshes they draw. A mesh is stored once, with its display mesh and, when kept, its
//! uploaded file, in a folder named by its digest; a model is one file named by the digest of its
//! id, in `records`. The store holds the one library:
//! uploads, fixtures sent from Fusion and fixtures made by hand are all models in it.

use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};

use openspindle_domain::models::composition::{Category, Model};
use openspindle_domain::models::library::StoredModel;
use openspindle_domain::models::library::{LIBRARY_LIMIT, ModelLibrary, asset_model, is_definition_model};
use openspindle_domain::models::model::{MODEL_LIMITS, ModelAsset, ModelFormat, ModelRef};
use openspindle_domain::models::naming::model_key;
use openspindle_formats::models::glb::{appearance, glb_stats, measure_bodies, validate_glb};
use serde_json::Value;
use tokio::sync::Mutex;

use crate::fs::{missing, write_atomic};
use crate::text::{is_sha256_hex, normalize_text, sha256_hex};

/// The most models the library holds.
pub const MAX_MODELS: usize = MODEL_LIMITS.models as usize;

const RECORD: &str = "record.json";
const MESH_FILE: &str = "mesh.glb";
/// The folder of the models' records, beside the meshes' folders.
const RECORDS: &str = "records";

fn format_name(format: ModelFormat) -> &'static str {
    match format {
        ModelFormat::Step => "step",
        ModelFormat::Glb => "glb",
    }
}

/// The record as the library reads it (`ModelAssetSchema`, the domain's `ModelAsset`): checked,
/// its names trimmed; None otherwise. Fields it does not know are left out; a record kept before
/// models had an appearance has none.
pub fn parse_record(value: &Value) -> Option<ModelAsset> {
    let record: ModelAsset = serde_json::from_value(value.clone()).ok()?;
    record.validate().ok()?;
    Some(record)
}

/// A GLB upload is its own mesh, so it is kept once, as the mesh.
fn source_file(record: &ModelAsset) -> Option<String> {
    let source = record.source.as_ref()?;
    Some(if source.sha256 == record.id {
        MESH_FILE.into()
    } else {
        format!("source.{}", format_name(source.format))
    })
}

fn mismatch(part: &str) -> String {
    format!("The model's {part} does not match its record.")
}

/// A library entry as stored: its record, display mesh and (when kept) uploaded file.
pub struct ModelEntry {
    pub record: Value,
    pub mesh: Vec<u8>,
    pub source: Option<Vec<u8>>,
}

/// `verifyModelEntry`: the id is the mesh's digest, the mesh is a valid self-contained GLB with
/// the triangles its record states, and the uploaded file matches its record. The library
/// trusts nothing its caller computed: the appearance is the one the mesh carries, and the
/// bodies' boxes the mesh's, lifted out and measured here once.
pub fn verify_entry(entry: &ModelEntry) -> Result<ModelAsset, String> {
    let mut record =
        parse_record(&entry.record).ok_or_else(|| "The model's record is not valid.".to_owned())?;
    if entry.mesh.len() as i64 != record.mesh.bytes {
        return Err(mismatch("mesh"));
    }
    validate_glb(&entry.mesh, MODEL_LIMITS.mesh_bytes as usize)?;
    if sha256_hex(&entry.mesh) != record.id {
        return Err(mismatch("mesh"));
    }
    if glb_stats(&entry.mesh)?.triangles as i64 != record.mesh.triangles {
        return Err(mismatch("triangle count"));
    }
    match (&entry.source, &record.source) {
        (None, None) => {}
        (Some(bytes), Some(source))
            if bytes.len() as i64 == source.bytes && sha256_hex(bytes) == source.sha256 => {}
        _ => return Err(mismatch("source file")),
    }
    record.appearance = appearance(&entry.mesh);
    record.collision_boxes = measure_bodies(&entry.mesh);
    Ok(record)
}

/// The store's rules over its folder: mesh entries are verified, a mesh is stored once (one that
/// came with a project gains its file when uploaded again), the store is bounded, and each
/// record is written after the files it draws, so an interrupted add leaves no entry. Changes
/// run one at a time.
pub struct ModelStore {
    directory: PathBuf,
    changes: Mutex<()>,
}

/// What a stored record reads as: missing, a valid record, or something unreadable.
enum Stored {
    Missing,
    Valid(Box<ModelAsset>),
    Unreadable,
}

impl ModelStore {
    pub fn new(user_data: &Path) -> Self {
        Self { directory: user_data.join("models"), changes: Mutex::new(()) }
    }

    fn folder(&self, id: &str) -> Result<PathBuf, String> {
        // Only a digest names a folder: never a path the page made up.
        if !is_sha256_hex(id) {
            return Err("Expected a SHA-256 digest.".into());
        }
        Ok(self.directory.join(id))
    }

    async fn stored(&self, id: &str) -> io::Result<Stored> {
        let Ok(folder) = self.folder(id) else { return Ok(Stored::Unreadable) };
        let text = match tokio::fs::read_to_string(folder.join(RECORD)).await {
            Ok(text) => text,
            Err(error) if missing(&error) => return Ok(Stored::Missing),
            Err(_) => return Ok(Stored::Unreadable),
        };
        Ok(match serde_json::from_str::<Value>(&text).ok().as_ref().and_then(parse_record) {
            Some(record) if record.id == id => Stored::Valid(Box::new(record)),
            _ => Stored::Unreadable,
        })
    }

    /// The record of model `id`; None when the library has no readable one.
    pub async fn asset(&self, id: &str) -> io::Result<Option<ModelAsset>> {
        Ok(match self.stored(id).await? {
            Stored::Valid(record) => Some(*record),
            _ => None,
        })
    }

    async fn file(&self, id: &str, name: &str) -> io::Result<Option<Vec<u8>>> {
        let Ok(folder) = self.folder(id) else { return Ok(None) };
        match tokio::fs::read(folder.join(name)).await {
            Ok(bytes) => Ok(Some(bytes)),
            Err(error) if missing(&error) => Ok(None),
            Err(error) => Err(error),
        }
    }

    async fn write(&self, id: &str, name: &str, contents: Vec<u8>) -> io::Result<()> {
        let folder = self.folder(id).map_err(io::Error::other)?;
        let name = name.to_owned();
        tokio::task::spawn_blocking(move || {
            std::fs::create_dir_all(&folder)?;
            write_atomic(&folder.join(name), &contents)
        })
        .await
        .map_err(io::Error::other)?
    }

    async fn write_record(&self, record: &ModelAsset) -> io::Result<()> {
        let json = serde_json::to_vec(record).map_err(io::Error::other)?;
        self.write(&record.id, RECORD, json).await
    }

    /// Every valid mesh, sorted by when it was added. A record present on disk but unreadable
    /// is left out here too, but `add_mesh` refuses to replace it, so it is never silently lost.
    pub async fn assets(&self) -> io::Result<Vec<ModelAsset>> {
        let mut entries = match tokio::fs::read_dir(&self.directory).await {
            Ok(entries) => entries,
            Err(error) if missing(&error) => return Ok(Vec::new()),
            Err(error) => return Err(error),
        };
        let mut records = Vec::new();
        while let Some(entry) = entries.next_entry().await? {
            let Ok(name) = entry.file_name().into_string() else { continue };
            if let Some(record) = self.asset(&name).await? {
                records.push(record);
            }
        }
        records.sort_by_key(|record| record.added_at);
        records.truncate(MAX_MODELS);
        Ok(records)
    }

    pub async fn mesh(&self, id: &str) -> io::Result<Option<Vec<u8>>> {
        if self.asset(id).await?.is_none() {
            return Ok(None);
        }
        self.file(id, MESH_FILE).await
    }

    pub async fn source(&self, id: &str) -> io::Result<Option<Vec<u8>>> {
        let Some(name) = self.asset(id).await?.as_ref().and_then(source_file) else { return Ok(None) };
        self.file(id, &name).await
    }

    /// Keeps a mesh alone, for a model made of it.
    pub async fn add_mesh(&self, entry: ModelEntry) -> Result<ModelAsset, String> {
        let _turn = self.changes.lock().await;
        self.keep_mesh(entry).await
    }

    async fn keep_mesh(&self, entry: ModelEntry) -> Result<ModelAsset, String> {
        let record = verify_entry(&entry)?;
        let ModelEntry { mesh, source, .. } = entry;
        let name = source_file(&record);
        let failed = |error: io::Error| error.to_string();
        match self.stored(&record.id).await.map_err(failed)? {
            Stored::Unreadable => {
                return Err(
                    "A model is already stored under this id but could not be read, so it was not replaced."
                        .into(),
                );
            }
            Stored::Valid(stored) => return Ok(*stored),
            Stored::Missing => {}
        }
        if self.assets().await.map_err(failed)?.len() >= MAX_MODELS {
            return Err(format!("The Models library holds at most {MAX_MODELS} models. Remove some first."));
        }
        self.write(&record.id, MESH_FILE, mesh).await.map_err(failed)?;
        if let (Some(source), Some(name)) = (source, name.as_deref())
            && name != MESH_FILE
        {
            self.write(&record.id, name, source).await.map_err(failed)?;
        }
        self.write_record(&record).await.map_err(failed)?;
        Ok(record)
    }

    // -----------------------------------------------------------------------------------------
    // The models

    fn record_file(&self, id: &str) -> PathBuf {
        // The digest of the id names the file: never a path an id made up.
        self.directory.join(RECORDS).join(format!("{}.json", sha256_hex(id.as_bytes())))
    }

    /// The models as they are kept, by name. A record that is unreadable, does not hold together,
    /// is not named by its file or is a machine definition's is left out, and said in the log.
    pub async fn models(&self) -> io::Result<Vec<StoredModel>> {
        let mut entries = match tokio::fs::read_dir(self.directory.join(RECORDS)).await {
            Ok(entries) => entries,
            Err(error) if missing(&error) => return Ok(Vec::new()),
            Err(error) => return Err(error),
        };
        let mut stored = Vec::new();
        while let Some(entry) = entries.next_entry().await? {
            let path = entry.path();
            if path.extension().is_none_or(|extension| extension != "json") {
                continue;
            }
            let read = tokio::fs::read_to_string(&path).await?;
            match serde_json::from_str::<StoredModel>(&read) {
                Ok(model)
                    if model.validate().is_ok()
                        && !is_definition_model(&model.model.id)
                        && self.record_file(&model.model.id) == path =>
                {
                    stored.push(model)
                }
                _ => log::warn!("the model record {} was not read", path.display()),
            }
        }
        stored.sort_by_cached_key(|stored| (model_key(&stored.model.name), stored.model.id.clone()));
        stored.truncate(LIBRARY_LIMIT);
        Ok(stored)
    }

    /// The library of the models as they are kept.
    pub async fn library(&self) -> io::Result<ModelLibrary> {
        ModelLibrary::of(self.models().await?).map_err(io::Error::other)
    }

    async fn write_model(&self, stored: &StoredModel) -> Result<(), String> {
        let json = serde_json::to_vec(stored).map_err(|error| error.to_string())?;
        let path = self.record_file(&stored.model.id);
        tokio::task::spawn_blocking(move || {
            if let Some(folder) = path.parent() {
                std::fs::create_dir_all(folder)?;
            }
            write_atomic(&path, &json)
        })
        .await
        .map_err(|error| error.to_string())?
        .map_err(|error| error.to_string())
    }

    /// Model `id` as it is kept; None when the store has none.
    pub async fn model(&self, id: &str) -> io::Result<Option<StoredModel>> {
        Ok(self.library().await?.stored(id))
    }

    /// Keeps an uploaded model: its mesh once, and a model of the mesh alone, tagged with
    /// nothing, under the mesh's id. A model the store has stays as it is.
    pub async fn upload(&self, entry: ModelEntry) -> Result<StoredModel, String> {
        let _turn = self.changes.lock().await;
        let asset = self.keep_mesh(entry).await?;
        let failed = |error: io::Error| error.to_string();
        let mut library = self.library().await.map_err(failed)?;
        if library.model(&asset.id).is_none() {
            library.add(asset_model(&asset)).map_err(|refusal| refusal.to_string())?;
            self.write_model(&library.stored(&asset.id).ok_or("The model was not kept.")?).await?;
        }
        library.stored(&asset.id).ok_or_else(|| "The model was not kept.".to_owned())
    }

    /// Puts `stored` in place of the store's model of its id, or keeps it as a new one. The
    /// meshes it draws are the store's.
    pub async fn put(&self, stored: StoredModel) -> Result<(), String> {
        let _turn = self.changes.lock().await;
        stored.validate().map_err(|invalid| invalid.to_string())?;
        self.has_meshes(&stored.model).await?;
        let mut library = self.library().await.map_err(|error| error.to_string())?;
        let id = stored.model.id.clone();
        match library.model(&id).is_some() {
            true => library.set(stored.model),
            false => library.add(stored.model),
        }
        .map_err(|refusal| refusal.to_string())?;
        library.validate().map_err(|invalid| invalid.to_string())?;
        self.write_model(&library.stored(&id).ok_or("The model was not kept.")?).await
    }

    /// Keeps a design sent from Autodesk Fusion as a fixture (`ModelLibrary::put_sent`): in place of
    /// the fixture of its name, or as a new one. The meshes it draws are the store's.
    pub async fn put_sent(&self, model: Model) -> Result<StoredModel, String> {
        let _turn = self.changes.lock().await;
        self.has_meshes(&model).await?;
        let mut library = self.library().await.map_err(|error| error.to_string())?;
        let id = library.put_sent(model).map_err(|refusal| refusal.to_string())?;
        library.validate().map_err(|invalid| invalid.to_string())?;
        let stored = library.stored(&id).ok_or("The model was not kept.")?;
        self.write_model(&stored).await?;
        Ok(stored)
    }

    /// Whether the store has every mesh `model` draws; Err names one it has not.
    async fn has_meshes(&self, model: &Model) -> Result<(), String> {
        for mesh in library_meshes(model) {
            let known = self.asset(&mesh).await.map_err(|error| error.to_string())?;
            if known.is_none() {
                return Err(format!("The model draws a mesh the store does not have ({mesh})."));
            }
        }
        Ok(())
    }

    /// Renames model `id`, and its root part with it.
    pub async fn rename(&self, id: &str, name: &str) -> Result<StoredModel, String> {
        let _turn = self.changes.lock().await;
        let mut library = self.library().await.map_err(|error| error.to_string())?;
        let mut model = library.model(id).cloned().ok_or("This model is no longer in the store.")?;
        let normalized = normalize_text(name);
        if !normalized.is_empty() {
            model.root.name = normalized.clone();
            model.name = normalized;
        }
        library.set(model).map_err(|refusal| refusal.to_string())?;
        let stored = library.stored(id).ok_or("This model is no longer in the store.")?;
        self.write_model(&stored).await?;
        Ok(stored)
    }

    /// Tags model `id` with what it is for, or takes the tag off.
    pub async fn tag(&self, id: &str, category: Category, on: bool) -> Result<StoredModel, String> {
        let _turn = self.changes.lock().await;
        let mut library = self.library().await.map_err(|error| error.to_string())?;
        library.tag(id, category, on).map_err(|refusal| refusal.to_string())?;
        let stored = library.stored(id).ok_or("This model is no longer in the store.")?;
        self.write_model(&stored).await?;
        Ok(stored)
    }

    /// Removes model `id`, and the meshes only it drew.
    pub async fn remove(&self, id: &str) -> Result<(), String> {
        let _turn = self.changes.lock().await;
        let mut library = self.library().await.map_err(|error| error.to_string())?;
        let Some(removed) = library.model(id).cloned() else { return Ok(()) };
        library.remove(id).map_err(|refusal| refusal.to_string())?;
        match tokio::fs::remove_file(self.record_file(id)).await {
            Err(error) if !missing(&error) => return Err(error.to_string()),
            _ => {}
        }
        let kept: BTreeSet<String> = library.models.iter().flat_map(library_meshes).collect();
        for mesh in library_meshes(&removed).into_iter().filter(|mesh| !kept.contains(mesh)) {
            let folder = self.folder(&mesh)?;
            match tokio::fs::remove_dir_all(folder).await {
                Err(error) if !missing(&error) => return Err(error.to_string()),
                _ => {}
            }
        }
        Ok(())
    }
}

/// The meshes of the store that a model draws, each once, in the order it first draws them.
pub fn library_meshes(model: &Model) -> Vec<String> {
    let mut ids: Vec<String> = Vec::new();
    for mesh in model.root.meshes() {
        if let ModelRef::Library { id } = mesh
            && !ids.contains(id)
        {
            ids.push(id.clone());
        }
    }
    ids
}
