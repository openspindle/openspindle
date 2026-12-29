//! A node of a model: a model, and every model a model is made of. Each has its own frame (mm, Z
//! up), its Origin, the mesh it draws, where it is mounted in its parent and how it moves there,
//! its own named points in its own frame, and its children, each a node of its own.

use std::sync::Arc;

use openspindle_machine_contract::Invalid;
use openspindle_machine_contract::primitives::{has_control_character, utf16_length};
use serde::{Deserialize, Serialize};

use super::frame_file::{self, is_identity, validate_frame};
use super::joint::JointMotion;
use super::path::{NodeId, NodePath};
use super::point::{Point, validate_points};
use crate::geometry::rotation::Frame3;
use crate::materials::material::MaterialRef;
use crate::models::geometry::Geometry;
use crate::models::model::{BoundingBox, MAX_BODIES, ModelRef, box_corners, points_bounds};
use crate::primitives::{Point3, check};
use openspindle_nc::numbers::trim_space;

/// The most nodes a model has, its root and all below it.
pub const NODE_LIMIT: usize = 256;

/// The most nodes from a model's root down to any of its nodes, the root included.
pub const DEPTH_LIMIT: usize = 16;

/// The length limit of a node's name.
pub const NODE_NAME_LIMIT: usize = 256;

/// What a node draws: a display mesh, where it is in the node, its box and the boxes it is
/// solid in.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MeshSource {
    /// The mesh: one bundled with the app, of the Models library or the project, or a plain box.
    pub source: ModelRef,
    /// Where the mesh is: a mesh point `p` (mm, Z up) is at `frame.apply(p)` in the node.
    #[serde(default, with = "frame_file", skip_serializing_if = "is_identity")]
    pub frame: Frame3,
    /// Its box, in the node's frame.
    pub bounding_box: BoundingBox,
    /// The boxes it is solid in, in the node's frame, where its box also holds open space or its
    /// mesh is of several bodies; empty: solid in its box.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub collision_boxes: Vec<BoundingBox>,
    /// Its exact geometry, in the mesh's own frame, which its triangles name (`_FACE`): a STEP
    /// file's, as the asset it was made from has it (`ModelAsset::geometry`); None for a GLB's
    /// or a plain box, which offer the box body of their node (`Geometry::box_body`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub geometry: Option<Arc<Geometry>>,
}

impl MeshSource {
    /// The boxes it is solid in: its bodies, else its box; a plain box is solid in its box.
    pub fn solids(&self) -> Vec<BoundingBox> {
        match (&self.source, self.collision_boxes.is_empty()) {
            (ModelRef::Box { .. }, _) | (_, true) => vec![self.bounding_box],
            _ => self.collision_boxes.clone(),
        }
    }

    pub fn validate(&self) -> Result<(), Invalid> {
        self.source.validate()?;
        validate_frame(&self.frame)?;
        self.bounding_box.validate()?;
        check(self.collision_boxes.len() <= MAX_BODIES, "A model has too many bodies.")?;
        self.collision_boxes.iter().try_for_each(BoundingBox::validate)?;
        self.geometry.as_ref().map_or(Ok(()), |geometry| geometry.validate())
    }
}

/// A model, or a model it is made of.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Node {
    /// Unique among its siblings; a model's root's names nothing, as paths start below it.
    pub id: NodeId,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mesh: Option<MeshSource>,
    /// The material it is drawn in, in place of its model's; None: its model's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub appearance: Option<MaterialRef>,
    /// Its frame in its parent's, where its model has it (a Fusion occurrence's transform);
    /// the root's is the identity.
    #[serde(default, with = "frame_file", skip_serializing_if = "is_identity")]
    pub transform: Frame3,
    #[serde(default, skip_serializing_if = "JointMotion::is_rigid")]
    pub joint: JointMotion,
    /// Its own points, in its own frame.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub points: Vec<Point>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<Node>,
}

impl Node {
    /// A node that draws nothing, of nothing, with no points: its Origin alone.
    pub fn empty(id: &str, name: &str) -> Self {
        Self {
            id: NodeId::new(id),
            name: name.to_owned(),
            mesh: None,
            appearance: None,
            transform: Frame3::IDENTITY,
            joint: JointMotion::Rigid,
            points: Vec::new(),
            children: Vec::new(),
        }
    }

    /// A plain box of this width, depth and height, from its frame's origin (its bottom-front-left
    /// corner) along X, Y and Z.
    pub fn box_of(id: &str, name: &str, size: Point3) -> Self {
        let mesh = MeshSource {
            source: ModelRef::Box { size },
            frame: Frame3::IDENTITY,
            bounding_box: BoundingBox { min: [0.0; 3], max: size },
            collision_boxes: Vec::new(),
            geometry: None,
        };
        Self { mesh: Some(mesh), ..Self::empty(id, name) }
    }

    /// One of its children, by id.
    pub fn child(&self, id: &NodeId) -> Option<&Node> {
        self.children.iter().find(|child| child.id == *id)
    }

    /// The node down `path` from it.
    pub fn at(&self, path: &NodePath) -> Option<&Node> {
        path.ids().iter().try_fold(self, |node, id| node.child(id))
    }

    /// The node down `path` from it, to change.
    pub fn at_mut(&mut self, path: &NodePath) -> Option<&mut Node> {
        path.ids().iter().try_fold(self, |node, id| node.children.iter_mut().find(|child| child.id == *id))
    }

    /// The material the node down `path` from it is drawn in: its own, else its nearest parent's
    /// that has one (it included); None where none of them has one.
    pub fn material_along(&self, path: &NodePath) -> Option<&MaterialRef> {
        let mut node = self;
        let mut material = node.appearance.as_ref();
        for id in path.ids() {
            let Some(child) = node.child(id) else {
                break;
            };
            node = child;
            material = node.appearance.as_ref().or(material);
        }
        material
    }

    /// One of its named points, by id.
    pub fn point(&self, id: &str) -> Option<&Point> {
        self.points.iter().find(|point| point.id == id)
    }

    /// It and every node below it, each by its path from it, parents before their children.
    pub fn nodes(&self) -> Vec<(NodePath, &Node)> {
        let mut nodes = vec![(NodePath::root(), self)];
        let mut index = 0;
        while index < nodes.len() {
            let (path, node) = nodes[index].clone();
            let below = node.children.iter().map(|child| (path.child(&child.id), child));
            nodes.splice(index + 1..index + 1, below);
            index += 1;
        }
        nodes
    }

    /// What it and every node below it draw, each mesh with where it is in this node's frame:
    /// its nodes' mounts down to it (every joint at 0), then the mesh's own frame. Parents before
    /// their children.
    pub fn placed_meshes(&self) -> Vec<(&MeshSource, Frame3)> {
        fn walk<'a>(node: &'a Node, at: Frame3, found: &mut Vec<(&'a MeshSource, Frame3)>) {
            if let Some(mesh) = &node.mesh {
                found.push((mesh, at.compose(&mesh.frame)));
            }
            for child in &node.children {
                walk(child, at.compose(&child.transform), found);
            }
        }
        let mut found = Vec::new();
        walk(self, Frame3::IDENTITY, &mut found);
        found
    }

    /// The box holding its mesh and its children, each where it is mounted at its joint's 0, in
    /// its own frame; None where it draws nothing and has nothing below it.
    pub fn bounds(&self) -> Option<BoundingBox> {
        let mut corners: Vec<Point3> =
            self.mesh.iter().flat_map(|mesh| box_corners(&mesh.bounding_box)).collect();
        for child in &self.children {
            if let Some(bounds) = child.bounds() {
                corners.extend(box_corners(&bounds).map(|corner| child.transform.apply(corner)));
            }
        }
        (!corners.is_empty()).then(|| points_bounds(&corners))
    }

    /// The meshes it draws: its own, then its children's.
    pub fn meshes(&self) -> Vec<&ModelRef> {
        self.nodes().into_iter().filter_map(|(_, node)| node.mesh.as_ref().map(|mesh| &mesh.source)).collect()
    }

    /// A model's root holds together: within the node and depth limits, every node valid.
    pub fn validate(&self) -> Result<(), Invalid> {
        let nodes = self.nodes();
        check(nodes.len() <= NODE_LIMIT, &format!("A model is made of at most {NODE_LIMIT} models."))?;
        check(
            nodes.iter().all(|(path, _)| path.ids().len() < DEPTH_LIMIT),
            &format!("A model's models go at most {DEPTH_LIMIT} deep."),
        )?;
        nodes.iter().try_for_each(|(_, node)| node.validate_own())
    }

    /// It holds together, its children aside: named, its points valid, its children's ids unique.
    fn validate_own(&self) -> Result<(), Invalid> {
        self.id.validate()?;
        let name = trim_space(&self.name);
        check(
            !name.is_empty() && utf16_length(name) <= NODE_NAME_LIMIT && !has_control_character(name),
            "Name each model, in at most 256 characters.",
        )?;
        if let Some(mesh) = &self.mesh {
            mesh.validate()?;
        }
        validate_frame(&self.transform)?;
        self.joint.validate()?;
        validate_points(&self.points)?;
        for (index, child) in self.children.iter().enumerate() {
            check(
                !self.children[..index].iter().any(|other| other.id == child.id),
                "Two models have the same id.",
            )?;
        }
        Ok(())
    }
}
