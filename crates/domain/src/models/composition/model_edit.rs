//! One change to a model of the library (`Model::apply`): its name, categories and materials,
//! and the name, material, box, joint, children and points of a node of it. New nodes and points
//! get their ids here.

use openspindle_machine_contract::Invalid;
use openspindle_machine_contract::telemetry::Axis;
use serde::{Deserialize, Serialize};

use super::category::Category;
use super::joint::JointMotion;
use super::model::Model;
use super::node::{MeshSource, Node};
use super::path::NodePath;
use super::point::Point;
use crate::geometry::rotation::Frame3;
use crate::materials::material::{Material, MaterialRef};
use crate::models::geometry::FeatureOfSize;
use crate::models::model::ModelRef;

/// Which end of a Slider's or Revolute's limits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Limit {
    Minimum,
    Maximum,
}

/// One change to a model; `node` is a path from its root (the root for an empty one).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ModelEdit {
    /// The model under another name.
    Rename {
        name: String,
    },
    /// Tagged with what it is for, or the tag taken off.
    Tag {
        category: Category,
        on: bool,
    },
    /// A material of its own, in place of its own of the same id or added.
    PutMaterial {
        material: Material,
    },
    /// Its own material `id` removed, and drawn in none where it or a node of it was.
    RemoveMaterial {
        id: String,
    },
    /// What the model is made of, apart from how it is drawn; None for nothing said.
    PhysicalMaterial {
        material: Option<String>,
    },
    /// The node drawn in `material`, or in none (the root: the model itself).
    Draw {
        node: NodePath,
        material: Option<MaterialRef>,
    },
    /// The node under another name (the root: the model itself).
    NodeName {
        node: NodePath,
        name: String,
    },
    /// One size of a node's box, mm.
    BoxSize {
        node: NodePath,
        axis: Axis,
        size: f64,
    },
    /// One axis of where a node's joint puts it in its parent, mm.
    Offset {
        node: NodePath,
        axis: Axis,
        value: f64,
    },
    /// Where a node's joint puts it in its parent, all three axes at once, mm (moved in the view).
    MoveNode {
        node: NodePath,
        offset: [f64; 3],
    },
    /// One axis of how a node's joint turns it in its parent, degrees.
    Angle {
        node: NodePath,
        axis: Axis,
        degrees: f64,
    },
    /// How a node moves in its parent.
    Joint {
        node: NodePath,
        joint: JointMotion,
    },
    /// One end of a Slider's or Revolute's limits, mm or degrees.
    JointLimit {
        node: NodePath,
        limit: Limit,
        value: f64,
    },
    /// What a node draws, its mesh kept in the models store.
    Mesh {
        node: NodePath,
        mesh: MeshSource,
    },
    /// A node and everything below it removed.
    RemoveNode {
        node: NodePath,
    },
    /// A new point at a node's frame's origin, named Point and its number.
    AddPoint {
        node: NodePath,
    },
    RemovePoint {
        node: NodePath,
        id: String,
    },
    PointName {
        node: NodePath,
        id: String,
        name: String,
    },
    PointFeature {
        node: NodePath,
        id: String,
        feature: Option<FeatureOfSize>,
    },
    /// Which way a point faces in its node's axes.
    PointDirection {
        node: NodePath,
        id: String,
        direction: Option<[f64; 3]>,
    },
    /// One axis of where a point is in its node's frame, mm.
    PointAt {
        node: NodePath,
        id: String,
        axis: Axis,
        value: f64,
    },
    /// A point moved to `at` in its node's frame, mm (picked in the view).
    MovePoint {
        node: NodePath,
        id: String,
        at: [f64; 3],
    },
}

impl Model {
    /// The model with `edit` made; refused where what it names is gone or the result is not a
    /// model.
    pub fn apply(&self, edit: &ModelEdit) -> Result<Model, Invalid> {
        let gone = || Invalid::new("It is no longer in the model.");
        let mut next = self.clone();
        match edit {
            ModelEdit::Rename { name } => {
                next.name = name.trim().to_owned();
                next.root.name = next.name.clone();
            }
            ModelEdit::Tag { category, on } => match on {
                true => _ = next.categories.insert(*category),
                false => _ = next.categories.remove(category),
            },
            ModelEdit::PutMaterial { material } => {
                match next.materials.iter_mut().find(|held| held.id == material.id) {
                    Some(held) => *held = material.clone(),
                    None => next.materials.push(material.clone()),
                }
            }
            ModelEdit::RemoveMaterial { id } => {
                let gone_material = Some(MaterialRef::Model(id.clone()));
                next.materials.retain(|material| material.id != *id);
                if next.appearance == gone_material {
                    next.appearance = None;
                }
                next.root.each_mut(&mut |node| {
                    if node.appearance == gone_material {
                        node.appearance = None;
                    }
                });
            }
            ModelEdit::PhysicalMaterial { material } => {
                next.physical_material =
                    material.as_deref().map(str::trim).filter(|text| !text.is_empty()).map(str::to_owned);
            }
            ModelEdit::Draw { node, material } => match node.is_root() {
                true => next.appearance = material.clone(),
                false => next.root.at_mut(node).ok_or_else(gone)?.appearance = material.clone(),
            },
            ModelEdit::NodeName { node, name } => {
                let name = name.trim().to_owned();
                if node.is_root() {
                    next.name = name.clone();
                }
                next.root.at_mut(node).ok_or_else(gone)?.name = name;
            }
            ModelEdit::BoxSize { node, axis, size } => {
                let mesh = next.root.at_mut(node).and_then(|node| node.mesh.as_mut()).ok_or_else(gone)?;
                let ModelRef::Box { size: sizes } = &mut mesh.source else {
                    return Err(Invalid::new("It does not draw a box."));
                };
                sizes[axis.index()] = *size;
                mesh.bounding_box.max[axis.index()] = mesh.bounding_box.min[axis.index()] + size;
            }
            ModelEdit::Offset { node, axis, value } => {
                next.root.at_mut(node).ok_or_else(gone)?.transform.origin[axis.index()] = *value;
            }
            ModelEdit::MoveNode { node, offset } => {
                next.root.at_mut(node).ok_or_else(gone)?.transform.origin = *offset;
            }
            ModelEdit::Angle { node, axis, degrees } => {
                let held = next.root.at_mut(node).ok_or_else(gone)?;
                let mut angles = held.transform.euler_angles();
                angles[axis.index()] = *degrees;
                held.transform = Frame3::euler(angles).with_origin(held.transform.origin);
            }
            ModelEdit::Joint { node, joint } => next.root.at_mut(node).ok_or_else(gone)?.joint = *joint,
            ModelEdit::JointLimit { node, limit, value } => {
                let held = next.root.at_mut(node).ok_or_else(gone)?;
                let (JointMotion::Slider { min, max, .. } | JointMotion::Revolute { min, max, .. }) =
                    &mut held.joint
                else {
                    return Err(Invalid::new("A Rigid joint has no limits."));
                };
                match limit {
                    Limit::Minimum => *min = *value,
                    Limit::Maximum => *max = *value,
                }
            }
            ModelEdit::Mesh { node, mesh } => {
                next.root.at_mut(node).ok_or_else(gone)?.mesh = Some(mesh.clone())
            }
            ModelEdit::RemoveNode { node } => {
                let (Some(parent), Some(id)) = (node.parent(), node.ids().last()) else {
                    return Err(Invalid::new("The model itself is removed from the library."));
                };
                let held = next.root.at_mut(&parent).ok_or_else(gone)?;
                held.children.retain(|child| child.id != *id);
            }
            ModelEdit::AddPoint { node } => {
                let held = next.root.at_mut(node).ok_or_else(gone)?;
                let n = (1..).find(|n| held.point(&format!("point-{n}")).is_none()).unwrap_or(1);
                held.points.push(Point::new(&format!("point-{n}"), &format!("Point {n}"), [0.0; 3]));
            }
            ModelEdit::RemovePoint { node, id } => {
                next.root.at_mut(node).ok_or_else(gone)?.points.retain(|point| point.id != *id);
            }
            ModelEdit::PointName { node, id, name } => {
                point_mut(&mut next, node, id)?.name = name.trim().to_owned()
            }
            ModelEdit::PointFeature { node, id, feature } => {
                point_mut(&mut next, node, id)?.feature = *feature
            }
            ModelEdit::PointDirection { node, id, direction } => {
                point_mut(&mut next, node, id)?.direction = *direction
            }
            ModelEdit::PointAt { node, id, axis, value } => {
                point_mut(&mut next, node, id)?.position[axis.index()] = *value;
            }
            ModelEdit::MovePoint { node, id, at } => point_mut(&mut next, node, id)?.position = *at,
        }
        next.validate()?;
        Ok(next)
    }
}

/// The point `id` of the node at `node` of `model`, to change.
fn point_mut<'a>(model: &'a mut Model, node: &NodePath, id: &str) -> Result<&'a mut Point, Invalid> {
    model
        .root
        .at_mut(node)
        .and_then(|node| node.points.iter_mut().find(|point| point.id == id))
        .ok_or_else(|| Invalid::new("It is no longer in the model."))
}

impl Node {
    /// It and every node below it, each changed by `change`.
    fn each_mut(&mut self, change: &mut dyn FnMut(&mut Node)) {
        change(self);
        for child in &mut self.children {
            child.each_mut(change);
        }
    }
}
