//! Stock blocks as the programs that cut them describe them.

use openspindle_machine_contract::Invalid;
use serde::{Deserialize, Serialize};

use super::surface::stock_surface;
use crate::geometry::rotation::round_nm;
use crate::materials::material::{Material, MaterialRef};
use crate::models::composition::{Model, Node};
use crate::primitives::{COORDINATE_LIMIT, check, trimmed};
use openspindle_nc::numbers::trim_space;

/// The materials a stock block is of, as the stock's Physical Material offers them.
pub const STOCK_MATERIALS: [&str; 4] = ["Wood", "Metal", "Plastic", "PCB"];

/// What stock a program describes is called while its material is not known.
pub const UNSPECIFIED_STOCK_NAME: &str = "Unspecified Material";

/// A stock block: the material machined, its size on the bed, and its display colour. Its text
/// fields are read trimmed, as the schema's parse returns them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Stock {
    #[serde(deserialize_with = "trimmed")]
    pub id: String,
    #[serde(deserialize_with = "trimmed")]
    pub name: String,
    #[serde(deserialize_with = "trimmed")]
    pub material: String,
    pub width: f64,
    pub depth: f64,
    pub height: f64,
    pub color: String,
    /// What the stock is called where a project has it; none for "Stock". The library's stocks
    /// have none: their `name` is the library's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

/// Stored stock is bounded like table coordinates; the machine's work area bounds it where it is
/// edited.
fn validate_dimension(label: &str, value: f64) -> Result<(), Invalid> {
    check(value.is_finite(), &format!("{label} is required."))?;
    check(value > 0.0, &format!("{label} must be greater than 0 mm."))?;
    check(value <= COORDINATE_LIMIT, &format!("{label} must be at most {COORDINATE_LIMIT} mm."))
}

/// `#` and three or six hex digits, of either case.
fn is_hex_colour(color: &str) -> bool {
    color.strip_prefix('#').is_some_and(|digits| {
        matches!(digits.len(), 3 | 6) && digits.bytes().all(|byte| byte.is_ascii_hexdigit())
    })
}

impl Stock {
    /// A stock of `id` whose material is not known (a program says its size alone): named and
    /// drawn as stock of no known material is.
    pub fn unspecified(id: &str, [width, depth, height]: [f64; 3]) -> Self {
        Self {
            id: id.to_owned(),
            name: UNSPECIFIED_STOCK_NAME.to_owned(),
            material: "Unspecified".to_owned(),
            width,
            depth,
            height,
            color: "#a9b3c0".to_owned(),
            label: None,
        }
    }

    /// The schema's checks, in its fields' order. The id, material and colour messages stand in
    /// for zod's own.
    pub fn validate(&self) -> Result<(), Invalid> {
        check(!trim_space(&self.id).is_empty(), "Enter a stock id.")?;
        check(!trim_space(&self.name).is_empty(), "Enter a stock name.")?;
        check(!trim_space(&self.material).is_empty(), "Enter a material.")?;
        validate_dimension("Width", self.width)?;
        validate_dimension("Depth", self.depth)?;
        validate_dimension("Height", self.height)?;
        check(is_hex_colour(&self.color), "Use a colour such as #a9b3c0.")
    }
}

impl Stock {
    /// The id of the project model a block is: its name, material and size, so the same block
    /// is one model however many setups or programs bring it.
    pub fn model_id(&self) -> String {
        let size =
            [self.width, self.depth, self.height].map(|value| format!("{}", round_nm(value))).join("x");
        let words = format!("stock {} {} {size}", self.name, self.material);
        let slug: String = words
            .chars()
            .map(|c| match c.is_ascii_alphanumeric() || c == '.' {
                true => c.to_ascii_lowercase(),
                false => '-',
            })
            .collect();
        slug.split('-').filter(|part| !part.is_empty()).collect::<Vec<_>>().join("-")
    }

    /// The block as a project model: a box of its size, named as the project calls it, of its
    /// physical material, drawn in its colour with the sheen its material names
    /// (`stock_surface`).
    pub fn model(&self) -> Model {
        let name = self.label.clone().unwrap_or_else(|| self.name.clone());
        let surface = stock_surface(&self.material);
        let appearance = Material {
            color: full_hex(&self.color),
            metallic: surface.metallic,
            roughness: surface.roughness,
            ..Material::new(APPEARANCE, &self.name)
        };
        Model {
            id: self.model_id(),
            name: name.clone(),
            categories: Default::default(),
            root: Node::box_of("stock", &name, [self.width, self.depth, self.height]),
            materials: vec![appearance],
            appearance: Some(MaterialRef::Model(APPEARANCE.to_owned())),
            physical_material: Some(self.material.clone()).filter(|material| !material.trim().is_empty()),
            fusion_document: None,
            definition: None,
        }
    }
}

/// The id of a stock model's own material, its appearance.
const APPEARANCE: &str = "appearance";

/// `#rgb` or `#rrggbb` as `#rrggbb`, lower case.
fn full_hex(color: &str) -> String {
    let digits = color.trim().trim_start_matches('#').to_ascii_lowercase();
    match digits.len() {
        3 => format!("#{}", digits.chars().flat_map(|digit| [digit, digit]).collect::<String>()),
        _ => format!("#{digits}"),
    }
}
