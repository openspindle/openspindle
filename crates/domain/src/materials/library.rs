//! The Materials library: the user's own materials, kept on this computer
//! (`storage/materials.json`). Nothing stored is the starter library.

use openspindle_machine_contract::Invalid;
use serde::{Deserialize, Serialize};

use super::material::{Material, validate_materials};

/// The user's own materials.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MaterialLibrary {
    pub materials: Vec<Material>,
}

impl Default for MaterialLibrary {
    /// The starter library.
    fn default() -> Self {
        Self { materials: starter_materials() }
    }
}

impl MaterialLibrary {
    pub fn validate(&self) -> Result<(), Invalid> {
        validate_materials(&self.materials)
    }

    /// Its material of that id.
    pub fn material(&self, id: &str) -> Option<&Material> {
        self.materials.iter().find(|material| material.id == id)
    }
}

/// An opaque material of `color`, as metallic and rough as said.
fn starter(id: &str, name: &str, color: &str, metallic: f64, roughness: f64) -> Material {
    Material { color: color.to_owned(), metallic, roughness, ..Material::new(id, name) }
}

/// The materials the library starts with: the metals, woods and plastics of a machine shop.
pub fn starter_materials() -> Vec<Material> {
    vec![
        starter("aluminium-machined", "Aluminium Machined", "#d6d9dc", 1.0, 0.3),
        starter("aluminium-anodized-black", "Aluminium Anodized Black", "#2b2d30", 1.0, 0.45),
        starter("steel", "Steel", "#c3c8ce", 1.0, 0.4),
        starter("brass", "Brass", "#d4b46a", 1.0, 0.35),
        starter("copper", "Copper", "#c27c4e", 1.0, 0.3),
        starter("mdf", "MDF", "#c7a477", 0.0, 0.9),
        starter("birch-plywood", "Birch Plywood", "#d9bf8f", 0.0, 0.8),
        Material {
            opacity: 0.35,
            clearcoat: 1.0,
            clearcoat_roughness: 0.03,
            ..starter("acrylic-clear", "Acrylic Clear", "#e8f0f2", 0.0, 0.05)
        },
        starter("pom-white", "POM White", "#f2f1ec", 0.0, 0.45),
        starter("abs-black", "ABS Black", "#1f2022", 0.0, 0.5),
        starter("rubber-black", "Rubber Black", "#1a1a1a", 0.0, 0.95),
        starter("fr4", "FR-4", "#cfc68f", 0.0, 0.6),
        Material {
            clearcoat: 1.0,
            clearcoat_roughness: 0.08,
            ..starter("paint-gloss-red", "Paint Gloss Red", "#b3261e", 0.0, 0.4)
        },
    ]
}
