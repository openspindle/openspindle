//! A material: a named appearance as the viewer draws it, glTF's metallic-roughness material
//! with its clearcoat and emission. The Materials library holds the user's own (`library`); a
//! model holds its own as well, and is drawn in one of either (`MaterialRef`).

use openspindle_machine_contract::Invalid;
use serde::{Deserialize, Serialize};

use crate::primitives::{check, validate_entity_id, validate_text};

/// A named appearance: its base colour, how metallic and rough it is, how opaque, its clearcoat
/// and the light it gives off.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Material {
    pub id: String,
    pub name: String,
    /// Its base colour, `#rrggbb`.
    pub color: String,
    /// 0 is a dielectric (plastic, wood, paint), 1 a metal.
    pub metallic: f64,
    /// 0 is a mirror, 1 fully diffuse.
    pub roughness: f64,
    /// 1 is opaque, 0 fully see-through.
    pub opacity: f64,
    /// How strong a clear varnish layer over it is, from 0 to 1.
    pub clearcoat: f64,
    /// How rough that layer is, from 0 to 1.
    pub clearcoat_roughness: f64,
    /// The light it gives off, `#rrggbb`; black for none.
    pub emission: String,
}

impl Material {
    /// A new material of `name`: opaque, matte light grey.
    pub fn new(id: &str, name: &str) -> Self {
        Self {
            id: id.to_owned(),
            name: name.to_owned(),
            color: "#b8bec6".to_owned(),
            metallic: 0.0,
            roughness: 0.6,
            opacity: 1.0,
            clearcoat: 0.0,
            clearcoat_roughness: 0.1,
            emission: "#000000".to_owned(),
        }
    }

    pub fn validate(&self) -> Result<(), Invalid> {
        validate_entity_id(&self.id)?;
        validate_text(&self.name)?;
        validate_color(&self.color)?;
        validate_color(&self.emission)?;
        for factor in [self.metallic, self.roughness, self.opacity, self.clearcoat, self.clearcoat_roughness]
        {
            check((0.0..=1.0).contains(&factor), "Use a value from 0 to 1.")?;
        }
        Ok(())
    }
}

/// A colour as `#rrggbb`.
pub fn validate_color(color: &str) -> Result<(), Invalid> {
    check(rgb(color).is_some(), "Use a colour as #rrggbb.")
}

/// `#rrggbb` as its red, green and blue; None for anything else.
pub fn rgb(color: &str) -> Option<[u8; 3]> {
    let digits = color.strip_prefix('#').filter(|digits| digits.len() == 6)?;
    let value = u32::from_str_radix(digits, 16).ok()?;
    Some([(value >> 16) as u8, (value >> 8) as u8, value as u8])
}

/// The material a model or one of its nodes is drawn in: one of the Materials library's, or one
/// of the model's own, by id.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MaterialRef {
    Library(String),
    Model(String),
}

/// A new id for a material of `name` among `materials`: its words in lower case, joined by
/// dashes, numbered when taken.
pub fn new_material_id(materials: &[Material], name: &str) -> String {
    let base: String = name
        .chars()
        .map(|c| match c.is_ascii_alphanumeric() {
            true => c.to_ascii_lowercase(),
            false => '-',
        })
        .collect();
    let base = base.split('-').filter(|part| !part.is_empty()).collect::<Vec<_>>().join("-");
    let base = match base.as_str() {
        "" => "material".to_owned(),
        joined => joined.to_owned(),
    };
    (1..)
        .map(|n| match n {
            1 => base.clone(),
            n => format!("{base}-{n}"),
        })
        .find(|id| materials.iter().all(|material| material.id != *id))
        .unwrap_or(base)
}

/// The most materials one list holds: the library's, or a model's own.
pub const MATERIAL_LIMIT: usize = 512;

/// Materials as one list holds them: each valid, no two of one id.
pub fn validate_materials(materials: &[Material]) -> Result<(), Invalid> {
    check(materials.len() <= MATERIAL_LIMIT, "There are too many materials.")?;
    for (index, material) in materials.iter().enumerate() {
        material.validate()?;
        check(
            !materials[..index].iter().any(|other| other.id == material.id),
            "Two materials have the same id.",
        )?;
    }
    Ok(())
}
