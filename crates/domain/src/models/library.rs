//! The Models library: the user's own models (an uploaded STEP or GLB, a design sent from
//! Fusion), each a `Model` tagged with what it is for. A fixture is a model tagged Fixture, and
//! any model becomes one by tagging it. The machine definitions' accessories are read from the machine definitions, never kept in it
//! (`definition_models`). Models are found by name (`model_key`), and a setup's occurrences by id in the
//! project's, the library's and the machine definitions' (`Models`).

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::LazyLock;

use openspindle_machine_contract::Invalid;
use serde::{Deserialize, Serialize};

use super::composition::{Category, MeshSource, Model, ModelSource, Node, NodeId};
use super::model::{MODEL_LIMITS, ModelAsset, ModelRef};
use super::naming::model_key;
use crate::geometry::rotation::Frame3;
use crate::machines::catalog::MACHINE_DEFINITIONS;
use crate::primitives::check;

/// The most models the library holds.
pub const LIBRARY_LIMIT: usize = MODEL_LIMITS.models as usize;

/// Why an edit of the library changed nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct ModelRefusal(pub &'static str);

/// What a machine definition's model refuses: it is read from the machine definition as the app has it.
const DEFINITION_MODEL: ModelRefusal = ModelRefusal("A model that comes with the app can't be changed.");

/// The models of every machine definition, as the machine definitions have them now: each machine definition's machine, then the models made
/// for it.
static DEFINITION_MODELS: LazyLock<Vec<Model>> = LazyLock::new(|| {
    MACHINE_DEFINITIONS
        .iter()
        .flat_map(|kit| std::iter::once(&kit.machine).chain(&kit.accessories).cloned())
        .collect()
});

/// The models of every machine definition, as the machine definitions have them now: never copied into a library, so a
/// library always has them as the app does.
pub fn definition_models() -> &'static [Model] {
    &DEFINITION_MODELS
}

/// Whether a model id is one of a machine definition's accessories.
pub fn is_definition_model(id: &str) -> bool {
    DEFINITION_MODELS.iter().any(|model| model.id == id)
}

/// A node's mesh drawing a mesh of the Models library (`ModelAsset`) where its file has it: its
/// box, bodies and exact geometry as the asset has them.
pub fn asset_mesh(asset: &ModelAsset) -> MeshSource {
    MeshSource {
        source: ModelRef::Library { id: asset.id.clone() },
        frame: Frame3::IDENTITY,
        bounding_box: asset.bounding_box,
        collision_boxes: asset.collision_boxes.clone(),
        geometry: asset.geometry.clone().map(Arc::from),
    }
}

/// A model of an uploaded file's mesh alone (`ModelAsset`): one node drawing it where its file
/// has it, tagged with nothing yet.
pub fn asset_model(asset: &ModelAsset) -> Model {
    let mesh = asset_mesh(asset);
    Model {
        id: asset.id.clone(),
        name: asset.name.clone(),
        categories: BTreeSet::new(),
        root: Node { mesh: Some(mesh), ..Node::empty(&asset.id, &asset.name) },
        materials: Vec::new(),
        appearance: None,
        physical_material: None,
        fusion_document: None,
        definition: None,
    }
}

/// A model as the library keeps it, each in its own entry: `{"model": …}`; what else an entry
/// holds is not read.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredModel {
    pub model: Model,
}

impl StoredModel {
    pub fn validate(&self) -> Result<(), Invalid> {
        self.model.validate()
    }
}

/// The user's own models.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ModelLibrary {
    pub models: Vec<Model>,
}

impl ModelLibrary {
    /// The library of models as they are kept; models that do not hold together are refused.
    pub fn of(stored: Vec<StoredModel>) -> Result<Self, Invalid> {
        let library = Self { models: stored.into_iter().map(|stored| stored.model).collect() };
        library.validate()?;
        Ok(library)
    }

    /// Its model of that id as it is kept.
    pub fn stored(&self, id: &str) -> Option<StoredModel> {
        Some(StoredModel { model: self.model(id)?.clone() })
    }

    /// Puts a design sent from Autodesk Fusion as a fixture (`sent_model`) in place of its fixture of
    /// that name (`model_key`), which keeps its id, its tags, colour and material, or adds it as a
    /// new one. The id it is kept under.
    pub fn put_sent(&mut self, sent: Model) -> Result<String, ModelRefusal> {
        let key = model_key(&sent.name);
        let held = self
            .models
            .iter()
            .find(|model| model.categories.contains(&Category::Fixture) && model_key(&model.name) == key)
            .cloned();
        let Some(held) = held else {
            let id = sent.id.clone();
            self.add(sent)?;
            return Ok(id);
        };
        let mut categories = held.categories;
        categories.extend(sent.categories);
        let root = Node { id: NodeId::new(&held.id), ..sent.root };
        let model = Model {
            id: held.id,
            categories,
            root,
            materials: held.materials,
            appearance: held.appearance,
            physical_material: None,
            fusion_document: None,
            ..sent
        };
        let id = model.id.clone();
        self.set(model)?;
        Ok(id)
    }

    /// Its model of that id.
    pub fn model(&self, id: &str) -> Option<&Model> {
        self.models.iter().find(|model| model.id == id)
    }

    /// Its model of that name (`model_key`).
    pub fn named(&self, name: &str) -> Option<&Model> {
        let key = model_key(name);
        self.models.iter().find(|model| model_key(&model.name) == key)
    }

    /// Adds a model of the user's own.
    pub fn add(&mut self, model: Model) -> Result<(), ModelRefusal> {
        if self.models.len() >= LIBRARY_LIMIT {
            return Err(ModelRefusal("The Models library is full."));
        }
        if is_definition_model(&model.id) || self.model(&model.id).is_some() {
            return Err(ModelRefusal("That model is already in the library."));
        }
        self.models.push(model);
        Ok(())
    }

    /// Puts `model` in place of the library's model of its id.
    pub fn set(&mut self, model: Model) -> Result<(), ModelRefusal> {
        let id = model.id.clone();
        *self.held_mut(&id)? = model;
        Ok(())
    }

    /// Removes a model of the user's own; projects that use it keep their copies.
    pub fn remove(&mut self, id: &str) -> Result<(), ModelRefusal> {
        self.held_mut(id)?;
        self.models.retain(|model| model.id != id);
        Ok(())
    }

    /// Tags a model with what it is for, or takes the tag off; nothing else about it changes.
    pub fn tag(&mut self, id: &str, category: Category, on: bool) -> Result<(), ModelRefusal> {
        let held = self.held_mut(id)?;
        match on {
            true => held.categories.insert(category),
            false => held.categories.remove(&category),
        };
        Ok(())
    }

    fn held_mut(&mut self, id: &str) -> Result<&mut Model, ModelRefusal> {
        if is_definition_model(id) {
            return Err(DEFINITION_MODEL);
        }
        self.models
            .iter_mut()
            .find(|model| model.id == id)
            .ok_or(ModelRefusal("This model is no longer in the library."))
    }

    pub fn validate(&self) -> Result<(), Invalid> {
        check(self.models.len() <= LIBRARY_LIMIT, "The Models library holds too many models.")?;
        for (index, model) in self.models.iter().enumerate() {
            model.validate()?;
            check(
                !is_definition_model(&model.id)
                    && !self.models[..index].iter().any(|other| other.id == model.id),
                "Two models have the same id.",
            )?;
        }
        Ok(())
    }
}

/// The models a setup's occurrences are of: the project's (the copies it keeps), the user's own and the
/// machine definitions', looked for in that order.
#[derive(Debug, Clone, Copy)]
pub struct Models<'a> {
    pub project: &'a [Model],
    pub library: &'a ModelLibrary,
    pub definition: &'a [Model],
}

impl<'a> Models<'a> {
    /// The project's, the library's and the machine definitions' accessories, in that order.
    pub fn all(&self) -> impl Iterator<Item = &'a Model> + 'a {
        self.project.iter().chain(&self.library.models).chain(self.definition)
    }

    /// The model of that name (`model_key`): the project's, else the user's own, else a machine definition's.
    pub fn named(&self, name: &str) -> Option<&'a Model> {
        let key = model_key(name);
        self.all().find(|model| model_key(&model.name) == key)
    }

    /// The library's and the machine definitions' accessories tagged `category`, as the library lists them.
    pub fn listed(&self, category: Category) -> Vec<&'a Model> {
        self.library
            .models
            .iter()
            .chain(self.definition)
            .filter(|model| model.categories.contains(&category))
            .collect()
    }
}

impl ModelSource for Models<'_> {
    fn model(&self, id: &str) -> Option<&Model> {
        self.all().find(|model| model.id == id)
    }
}
