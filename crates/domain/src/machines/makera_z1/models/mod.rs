//! The models made for the Z1, as its machine definition has them: each a node tree in its own frame, with its
//! points, its parts and their joints, and no position; setups place them.

pub mod dowel_pin;
pub mod l_bracket;
pub mod low_profile_vise;
pub(crate) mod low_profile_vise_design;
pub mod mdf_board;
pub mod top_clamp;

use std::collections::BTreeSet;

use crate::materials::material::{Material, MaterialRef};
use crate::models::composition::{Category, Model, Node};

/// A material of the machine definition's accessories, opaque and without clearcoat.
fn definition_material(id: &str, name: &str, color: &str, metallic: f64, roughness: f64) -> Material {
    Material { color: color.to_owned(), metallic, roughness, ..Material::new(id, name) }
}

/// Makera's machined aluminium: the machine and its bed, the L-brackets, the top clamp and the
/// vise; lighter than the steel dowel pins.
pub fn aluminium() -> Material {
    definition_material("aluminium", "Aluminium, machined", "#d6d9dc", 1.0, 0.3)
}

/// The dowel pins' steel.
pub fn steel() -> Material {
    definition_material("steel", "Steel", "#c3c8ce", 1.0, 0.4)
}

/// A board's MDF.
pub fn mdf(id: &str, name: &str, color: &str) -> Material {
    definition_material(id, name, color, 0.0, 0.95)
}

/// `root` drawn in `material`, its own.
pub(crate) fn model_of(id: &str, name: &str, category: Category, root: Node, material: Material) -> Model {
    Model {
        id: id.to_owned(),
        name: name.to_owned(),
        categories: BTreeSet::from([category]),
        root,
        appearance: Some(MaterialRef::Model(material.id.clone())),
        physical_material: None,
        fusion_document: None,
        definition: None,
        materials: vec![material],
    }
}

/// A model of the machine definition, tagged Fixture: `root`, drawn in `material`.
fn fixture(root: Node, material: Material) -> Model {
    let (id, name) = (root.id.as_str().to_owned(), root.name.clone());
    model_of(&id, &name, Category::Fixture, root, material)
}

/// The machine definition's accessories, in the order the library lists them.
pub fn z1_models() -> Vec<Model> {
    vec![
        l_bracket::z1_l_bracket_thick(),
        l_bracket::z1_l_bracket_thin(),
        top_clamp::z1_top_clamp(),
        dowel_pin::z1_dowel_pin(),
        low_profile_vise::z1_low_profile_vise(),
        mdf_board::z1_mdf_board(),
    ]
}
