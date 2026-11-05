//! A model as the library holds it: a tree of nodes with a name, the categories it is listed
//! under, its own materials and the material it is drawn in. The machine, a fixture, a board, a stock and a part are all
//! models; only their categories differ.

use std::collections::BTreeSet;

use openspindle_machine_contract::Invalid;
use serde::{Deserialize, Serialize};

use super::category::Category;
use super::node::Node;
use super::path::NodePath;
use crate::materials::material::{Material, MaterialRef, validate_materials};
use crate::primitives::{check, validate_entity_id, validate_text};

/// A model of the library: its root node (and what it is made of below it), what it is for, its
/// own materials (its Model materials) and the material it is drawn in.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Model {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub categories: BTreeSet<Category>,
    pub root: Node,
    /// Its own materials, which it and its nodes may be drawn in.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub materials: Vec<Material>,
    /// The material it is drawn in; None: in its meshes' own colours.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub appearance: Option<MaterialRef>,
    /// What it is made of, apart from how it is drawn: its physical material as a CAM program
    /// names it ("Aluminum 6061", "Wood", "PCB"); None where nothing says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub physical_material: Option<String>,
    /// The Autodesk Fusion document it is the design of (its lineage id), where it was imported
    /// from one: models of one document are one design, whatever their names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fusion_document: Option<String>,
    /// For a copy of a machine definition's machine model (a machine of the user's own): the machine definition
    /// (`MachineDefinition::id`) whose machine it is, which decides its NC, firmware and probing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub definition: Option<String>,
}

impl Model {
    pub fn validate(&self) -> Result<(), Invalid> {
        validate_entity_id(&self.id)?;
        validate_text(&self.name)?;
        if let Some(kit) = &self.definition {
            validate_entity_id(kit)?;
        }
        validate_materials(&self.materials)?;
        for text in [&self.physical_material, &self.fusion_document].into_iter().flatten() {
            validate_text(text)?;
        }
        let own = |material: &Option<MaterialRef>| match material {
            Some(MaterialRef::Model(id)) => self.own_material(id).is_some(),
            Some(MaterialRef::Library(_)) | None => true,
        };
        check(
            own(&self.appearance) && self.root.nodes().iter().all(|(_, node)| own(&node.appearance)),
            "A model is drawn in a material of its own it does not have.",
        )?;
        self.root.validate()
    }

    /// The material its node at `path` is drawn in: the node's own, else its nearest parent's,
    /// else the model's; None for none.
    pub fn material_at(&self, path: &NodePath) -> Option<&MaterialRef> {
        self.root.material_along(path).or(self.appearance.as_ref())
    }

    /// Its own material of that id.
    pub fn own_material(&self, id: &str) -> Option<&Material> {
        self.materials.iter().find(|material| material.id == id)
    }
}

/// Where the resolver finds the models occurrences are of, by id: the machine definitions' (read live), the
/// Models library's and the project's.
pub trait ModelSource {
    fn model(&self, id: &str) -> Option<&Model>;
}
