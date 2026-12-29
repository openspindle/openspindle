//! Named points of a model's nodes, each in its own node's frame, with a direction where it has
//! one (an axis, a face's outward normal); and how anything names a face, an edge, a vertex or a
//! named point of a node of a setup (`GeometryRef`) or of its own model (`OwnRef`).

use std::fmt;

use openspindle_machine_contract::Invalid;
use serde::{Deserialize, Serialize};

use super::path::{NodeId, NodePath, NodeRef};
use crate::models::geometry::{Entity, FeatureOfSize};
use crate::primitives::{Point3, check, validate_entity_id, validate_point3, validate_text};

/// The most named points a node has.
pub const POINT_LIMIT: usize = 264;

fn is_zero(point: &Point3) -> bool {
    point.iter().all(|value| *value == 0.0)
}

/// What other software calls a point, as the importer of its files has it: the importer's own
/// key ("fusion"), the point's name there, and where that software's point is from this one, in
/// the node's axes, when they differ.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Alias {
    pub importer: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub offset: Point3,
}

/// A named point of a node (a datum point, as Fusion's construction points and joint origins), in
/// the node's own frame (mm).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Point {
    /// Unique among its node's points, and never changes: references name it by this.
    pub id: String,
    pub name: String,
    pub position: Point3,
    /// Its direction, a unit vector: an axis, a face's outward normal; None for a point without
    /// one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub direction: Option<Point3>,
    /// The feature of size it is the centre of, along its axis: a hole's or a slot's (internal),
    /// or a pin's (external); None for the rest (a corner, a face, a datum). What a model drawn
    /// by a mesh alone says of its holes and pins, which an exact body has as its cylinders.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feature: Option<FeatureOfSize>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<Alias>,
}

impl Point {
    /// A point with nothing more said of it.
    pub fn new(id: &str, name: &str, position: Point3) -> Self {
        Self {
            id: id.to_owned(),
            name: name.to_owned(),
            position,
            direction: None,
            feature: None,
            aliases: Vec::new(),
        }
    }

    /// The same, with a direction.
    pub fn with_axis(self, axis: Point3) -> Self {
        Self { direction: Some(axis), ..self }
    }

    /// The same, the centre of a feature of size.
    pub fn with_feature(self, feature: FeatureOfSize) -> Self {
        Self { feature: Some(feature), ..self }
    }

    /// What the software of the importer `importer` calls it; None where it names it nothing.
    pub fn alias(&self, importer: &str) -> Option<&Alias> {
        self.aliases.iter().find(|alias| alias.importer == importer)
    }

    pub fn validate(&self) -> Result<(), Invalid> {
        validate_entity_id(&self.id)?;
        validate_text(&self.name)?;
        validate_point3(&self.position)?;
        if let Some(axis) = &self.direction {
            let length = axis.iter().map(|value| value * value).sum::<f64>().sqrt();
            check(
                axis.iter().all(|value| value.is_finite()) && (length - 1.0).abs() < 1e-6,
                "A point's direction is a unit vector.",
            )?;
        }
        for alias in &self.aliases {
            validate_entity_id(&alias.importer)?;
            validate_text(&alias.name)?;
            validate_point3(&alias.offset)?;
        }
        Ok(())
    }
}

/// Whether a node's points hold together: each valid, their ids unique, not too many.
pub fn validate_points(points: &[Point]) -> Result<(), Invalid> {
    check(points.len() <= POINT_LIMIT, "Too many points.")?;
    for (index, point) in points.iter().enumerate() {
        point.validate()?;
        check(!points[..index].iter().any(|other| other.id == point.id), "Two points have the same id.")?;
    }
    Ok(())
}

/// A face, an edge, a vertex or a named point of a setup, or a node's Origin: `entity` of the
/// node `node` of the occurrence `use`'s model, of its body (`Geometry`) or its points.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GeometryRef {
    pub occurrence: NodeId,
    #[serde(default, skip_serializing_if = "NodePath::is_root")]
    pub node: NodePath,
    #[serde(default)]
    pub entity: Entity,
}

impl GeometryRef {
    pub fn new(node: &NodeRef, entity: Entity) -> Self {
        Self { occurrence: node.occurrence.clone(), node: node.node.clone(), entity }
    }

    /// The node it is of.
    pub fn node_ref(&self) -> NodeRef {
        NodeRef::new(&self.occurrence, self.node.clone())
    }

    pub fn validate(&self) -> Result<(), Invalid> {
        self.occurrence.validate()?;
        self.node.validate()?;
        self.entity.validate()
    }

    /// Its id as a choice or a target: "stock#vertex-6", "vise/sliding-jaw#face-4",
    /// "bed#point-dowel-1", "work-origin#origin".
    pub fn key(&self) -> String {
        let entity = match &self.entity {
            Entity::Face(index) => format!("face-{index}"),
            Entity::Edge(index) => format!("edge-{index}"),
            Entity::Vertex(index) => format!("vertex-{index}"),
            Entity::Point(id) => format!("point-{id}"),
            Entity::Origin => "origin".to_owned(),
        };
        format!("{}#{entity}", self.node_ref())
    }

    /// The reference a key names (`key`).
    pub fn from_key(key: &str) -> Option<Self> {
        let (node, entity) = key.split_once('#')?;
        let (use_id, path) = match node.split_once('/') {
            Some((use_id, path)) => (use_id, NodePath::of(&path.split('/').collect::<Vec<_>>())),
            None => (node, NodePath::root()),
        };
        let index = |rest: &str| rest.parse::<u32>().ok();
        let entity = match entity.split_once('-') {
            _ if entity == "origin" => Entity::Origin,
            Some(("face", rest)) => Entity::Face(index(rest)?),
            Some(("edge", rest)) => Entity::Edge(index(rest)?),
            Some(("vertex", rest)) => Entity::Vertex(index(rest)?),
            Some(("point", rest)) => Entity::point(rest),
            _ => return None,
        };
        let reference = Self { occurrence: NodeId::new(use_id), node: path, entity };
        reference.validate().ok().map(|()| reference)
    }
}

impl fmt::Display for GeometryRef {
    /// "vise/sliding-jaw: face 4".
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.node_ref(), self.entity)
    }
}

/// A face, an edge, a vertex or a named point of an occurrence's own model, as its relation and its joint
/// states name it: of the node `node` (the root by default); the root's Origin by default.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OwnRef {
    #[serde(default, skip_serializing_if = "NodePath::is_root")]
    pub node: NodePath,
    #[serde(default)]
    pub entity: Entity,
}

impl OwnRef {
    pub fn new(node: NodePath, entity: Entity) -> Self {
        Self { node, entity }
    }

    /// The same, of the occurrence `occurrence`.
    pub fn of(&self, use_id: &NodeId) -> GeometryRef {
        GeometryRef { occurrence: use_id.clone(), node: self.node.clone(), entity: self.entity.clone() }
    }

    pub fn validate(&self) -> Result<(), Invalid> {
        self.node.validate()?;
        self.entity.validate()
    }
}
