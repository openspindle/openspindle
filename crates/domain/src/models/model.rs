//! Models: uploaded CAD files and the meshes the viewer draws from them, the record the
//! Models library and a project keep of each (`ModelAsset`), and the one way anything names a
//! model (`ModelRef`).

use std::sync::Arc;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use openspindle_machine_contract::Invalid;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::geometry::Geometry;
use crate::geometry::rotation::Frame3;
use crate::primitives::{Point3, check, trimmed, validate_point3, validate_text};

/// A SHA-256 digest in lower-case hex.
fn validate_sha256(text: &str) -> Result<(), Invalid> {
    check(
        text.len() == 64 && text.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f')),
        "Expected a SHA-256 digest.",
    )
}

const MIB: i64 = 1024 * 1024;

/// The limits of uploaded CAD files, their meshes and the library.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelLimits {
    /// An uploaded STEP or GLB file.
    pub source_bytes: i64,
    /// A stored display mesh (binary glTF).
    pub mesh_bytes: i64,
    /// Triangles in one display mesh.
    pub triangles: i64,
    /// Models in the library.
    pub models: i64,
}

/// Uploaded CAD files and the meshes the viewer draws from them.
pub const MODEL_LIMITS: ModelLimits =
    ModelLimits { source_bytes: 64 * MIB, mesh_bytes: 32 * MIB, triangles: 1_000_000, models: 500 };

/// The most bodies a model's asset keeps the boxes of (`ModelAsset::bodies`).
pub const MAX_BODIES: usize = 64;

/// A model is its display mesh: the SHA-256 of the mesh's GLB bytes, verifiable anywhere.
pub type ModelId = String;

/// `ModelIdSchema`.
pub fn validate_model_id(id: &str) -> Result<(), Invalid> {
    validate_sha256(id)
}

/// The file a model's mesh was made from: a STEP file a user added, or a GLB Fusion sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ModelFormat {
    Step,
    Glb,
}

/// Millimetres, Z up: the model as authored, before any placement.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct BoundingBox {
    pub min: Point3,
    pub max: Point3,
}

impl BoundingBox {
    pub const fn new(min: Point3, max: Point3) -> Self {
        Self { min, max }
    }

    /// Its width, depth and height.
    pub fn size(&self) -> Point3 {
        [0, 1, 2].map(|axis| self.max[axis] - self.min[axis])
    }

    pub fn center(&self) -> Point3 {
        [0, 1, 2].map(|axis| (self.min[axis] + self.max[axis]) / 2.0)
    }

    pub fn translated(&self, by: Point3) -> Self {
        Self {
            min: [0, 1, 2].map(|axis| self.min[axis] + by[axis]),
            max: [0, 1, 2].map(|axis| self.max[axis] + by[axis]),
        }
    }

    /// The smallest box holding both.
    pub fn union(&self, other: &Self) -> Self {
        Self {
            min: [0, 1, 2].map(|axis| self.min[axis].min(other.min[axis])),
            max: [0, 1, 2].map(|axis| self.max[axis].max(other.max[axis])),
        }
    }

    /// Its eight corners.
    pub fn corners(&self) -> [Point3; 8] {
        box_corners(self)
    }

    pub fn validate(&self) -> Result<(), Invalid> {
        validate_point3(&self.min)?;
        validate_point3(&self.max)?;
        check(
            self.min.iter().zip(self.max).all(|(min, max)| *min <= max),
            "Model bounds must not be inverted.",
        )
    }
}

/// A box's eight corners.
pub fn box_corners(bounds: &BoundingBox) -> [Point3; 8] {
    std::array::from_fn(|corner| {
        [0, 1, 2].map(|axis| if corner & (1 << axis) != 0 { bounds.max[axis] } else { bounds.min[axis] })
    })
}

/// The box that holds the points, of which there is at least one.
pub fn points_bounds(points: &[Point3]) -> BoundingBox {
    BoundingBox {
        min: [0, 1, 2].map(|axis| points.iter().fold(f64::INFINITY, |low, point| low.min(point[axis]))),
        max: [0, 1, 2].map(|axis| points.iter().fold(f64::NEG_INFINITY, |high, point| high.max(point[axis]))),
    }
}

/// The box that holds `bounds` placed by `frame`: its corners turned and moved.
pub fn bounds_in(bounds: &BoundingBox, frame: &Frame3) -> BoundingBox {
    points_bounds(&box_corners(bounds).map(|corner| frame.apply(corner)))
}

/// A byte or triangle count from 1 to `limit`; the message stands in for zod's own.
fn validate_count(value: i64, limit: i64, what: &str) -> Result<(), Invalid> {
    check(value > 0 && value <= limit, &format!("Use {what} from 1 to {limit}."))
}

/// The uploaded file, kept so the mesh can be rebuilt; models that came with a project have none.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceFile {
    pub format: ModelFormat,
    #[serde(deserialize_with = "trimmed")]
    pub file_name: String,
    pub bytes: i64,
    pub sha256: String,
}

impl SourceFile {
    pub fn validate(&self) -> Result<(), Invalid> {
        validate_text(&self.file_name)?;
        validate_count(self.bytes, MODEL_LIMITS.source_bytes, "a file size")?;
        validate_sha256(&self.sha256)
    }
}

/// A model's display mesh: its size and triangles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelMesh {
    pub bytes: i64,
    pub triangles: i64,
}

impl ModelMesh {
    pub fn validate(&self) -> Result<(), Invalid> {
        validate_count(self.bytes, MODEL_LIMITS.mesh_bytes, "a mesh size")?;
        validate_count(self.triangles, MODEL_LIMITS.triangles, "a triangle count")
    }
}

/// How a model looks as its file says, lifted out once when its asset is made (the GLB's bytes
/// are never rewritten): the colour of a Autodesk Fusion part's appearance, `#rrggbb`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelAppearance {
    pub color: String,
}

impl ModelAppearance {
    pub fn validate(&self) -> Result<(), Invalid> {
        let bytes = self.color.as_bytes();
        check(
            bytes.len() == 7 && bytes[0] == b'#' && bytes[1..].iter().all(u8::is_ascii_hexdigit),
            "Use a colour as #rrggbb.",
        )
    }
}

/// A model: its display mesh (a self-contained GLB kept beside the record, the id the SHA-256 of
/// its bytes), its name, the file it was uploaded from when that is kept, its box (millimetres, Z
/// up, in the GLB's own frame, normalised to the bed's axes) and how it looks. The Models library
/// keeps one per model, and a project one per model it uses (`ProjectModel`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelAsset {
    pub id: ModelId,
    #[serde(deserialize_with = "trimmed")]
    pub name: String,
    pub source: Option<SourceFile>,
    pub mesh: ModelMesh,
    pub bounding_box: BoundingBox,
    /// When the model entered the library or the project, in milliseconds since the epoch.
    pub added_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub appearance: Option<ModelAppearance>,
    /// The boxes its bodies fill, in the same frame as `bounds`, measured from its mesh when the
    /// asset is made (`formats::models::glb::measure_bodies`): what a fixture made of it collides
    /// as. Empty for a model of one body: solid in its box.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub collision_boxes: Vec<BoundingBox>,
    /// Its exact faces, where its file holds them (a STEP file's), which its mesh's triangles
    /// name (`Geometry`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub geometry: Option<Box<Geometry>>,
}

impl ModelAsset {
    pub fn validate(&self) -> Result<(), Invalid> {
        validate_model_id(&self.id)?;
        validate_text(&self.name)?;
        if let Some(source) = &self.source {
            source.validate()?;
        }
        self.mesh.validate()?;
        self.bounding_box.validate()?;
        if let Some(appearance) = &self.appearance {
            appearance.validate()?;
        }
        check(self.collision_boxes.len() <= MAX_BODIES, "A model has too many bodies.")?;
        for body in &self.collision_boxes {
            body.validate()?;
        }
        if let Some(geometry) = &self.geometry {
            geometry.validate()?;
        }
        check(self.added_at >= 0, "Use a time of 0 or later.")
    }
}

/// A model a project uses (its part, its fixtures' models), saved with it: its asset, without the
/// uploaded file, and its display mesh, base64 in the file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProjectModel {
    pub asset: ModelAsset,
    #[serde(rename = "mesh", serialize_with = "to_base64", deserialize_with = "from_base64")]
    pub glb: Arc<[u8]>,
}

impl ProjectModel {
    pub fn validate(&self) -> Result<(), Invalid> {
        self.asset.validate()?;
        check(self.asset.source.is_none(), "A project model carries no uploaded file.")?;
        check(self.glb.len() as i64 <= MODEL_LIMITS.mesh_bytes, "The model's mesh is too large.")?;
        check(self.glb.starts_with(b"glTF"), "Invalid model data.")
    }
}

fn to_base64<S: Serializer>(bytes: &Arc<[u8]>, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(&STANDARD.encode(bytes))
}

fn from_base64<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Arc<[u8]>, D::Error> {
    let text = String::deserialize(deserializer)?;
    STANDARD.decode(text).map(Arc::from).map_err(|_| serde::de::Error::custom("Invalid model data."))
}

/// A bundled model's path under the assets: `models/<name>.glb`, its name letters, digits, `_`
/// and `-`, in either case.
fn validate_bundled_path(path: &str) -> Result<(), Invalid> {
    let lower = path.to_ascii_lowercase();
    let name = lower.strip_prefix("models/").and_then(|rest| rest.strip_suffix(".glb"));
    let ok = name.is_some_and(|name| {
        !name.is_empty()
            && name.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
    });
    check(ok, "Use a model bundled with the app.")
}

/// Which model something is drawn with: one bundled with the app (by its path under the assets),
/// one of the Models library or of the project (by id), or a plain box of a size (mm). Every
/// reference to a model is one of these. A saved project names its own models only
/// (`ModelRef::saved`), so a file never depends on the Models library.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum ModelRef {
    Bundled { path: String },
    Library { id: ModelId },
    Project { id: ModelId },
    Box { size: Point3 },
}

impl Default for ModelRef {
    /// An empty box.
    fn default() -> Self {
        Self::Box { size: [0.0; 3] }
    }
}

impl Eq for ModelRef {}

impl std::hash::Hash for ModelRef {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        std::mem::discriminant(self).hash(state);
        match self {
            Self::Bundled { path } => path.hash(state),
            Self::Library { id } | Self::Project { id } => id.hash(state),
            Self::Box { size } => size.iter().for_each(|value| value.to_bits().hash(state)),
        }
    }
}

impl std::fmt::Display for ModelRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Bundled { path } => f.write_str(path),
            Self::Library { id } => write!(f, "library model {id}"),
            Self::Project { id } => write!(f, "project model {id}"),
            Self::Box { .. } => f.write_str("box"),
        }
    }
}

impl ModelRef {
    pub fn validate(&self) -> Result<(), Invalid> {
        match self {
            Self::Bundled { path } => validate_bundled_path(path),
            Self::Library { id } | Self::Project { id } => validate_model_id(id),
            Self::Box { size } => {
                validate_point3(size)?;
                check(size.iter().all(|value| *value >= 0.0), "A box's size is 0 or more.")
            }
        }
    }

    /// The path of a bundled model; None for the rest.
    pub fn bundled_path(&self) -> Option<&str> {
        match self {
            Self::Bundled { path } => Some(path),
            _ => None,
        }
    }

    /// The id of a model of the Models library or of the project (the same model either way: the
    /// SHA-256 of its mesh); None for a bundled model or a box.
    pub fn model_id(&self) -> Option<&str> {
        match self {
            Self::Library { id } | Self::Project { id } => Some(id),
            _ => None,
        }
    }

    pub fn is_box(&self) -> bool {
        matches!(self, Self::Box { .. })
    }

    /// As a saved project names it: a model of the Models library is the project's own there.
    pub fn saved(&self) -> Self {
        match self {
            Self::Library { id } => Self::Project { id: id.clone() },
            other => other.clone(),
        }
    }
}
