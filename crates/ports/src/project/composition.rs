//! A setup's assembly as the composition resolves it: the composition's types as the ports' own
//! vocabulary (re-exported, never copied), and the outline's tree of resolved nodes. Frames are in
//! table coordinates (the table's), mm.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

pub use openspindle_domain::geometry::rotation::{Frame3, round_nm};
pub use openspindle_domain::geometry::vec3;
pub use openspindle_domain::machines::catalog::NO_DEFINITION;
pub use openspindle_domain::materials::library::MaterialLibrary;
pub use openspindle_domain::materials::material::{Material, MaterialRef, new_material_id};
pub use openspindle_domain::models::composition::{
    Alias, Category, Constraint, ConstraintKind, Datum, GeometryRef, JointMotion, JointState, Limit,
    MeshSource, Model, ModelEdit, Node, NodeId, NodePath, NodePoint, NodeRef, Occurrence, OccurrencePoint,
    OccurrenceSource, OwnRef, Point, PositionBasis, Relation,
};
pub use openspindle_domain::models::geometry::{
    BOX_FACES, BodyPoint, BoxFace, Curve, Edge, Entity, Face, FeatureOfSize, Geometry, PointRole, Surface,
    box_edge, box_entity_name, box_points, box_vertex,
};
pub use openspindle_domain::models::model::{BoundingBox, ModelRef};
pub use openspindle_domain::setup::uses::{OccurrenceEdit, OccurrenceFlags, occurrence_of};

use super::Finish;

/// What a node draws: its model, where its mesh is in the node's frame, and the box it fills.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MeshOutline {
    /// A box draws the box only.
    pub source: ModelRef,
    /// Where the mesh is in the node's frame.
    pub frame: Frame3,
    /// The mesh's box, in the mesh's own coordinates.
    pub bounding_box: BoundingBox,
    /// The boxes its bodies fill, which it collides as; without them it is solid in its box.
    pub collision_boxes: Vec<BoundingBox>,
}

/// Where a node moves in its parent: how, and how far it is.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct JointOutline {
    /// Its model's joint, in its parent's frame (a vise jaw's axis and range).
    pub motion: JointMotion,
    /// Where it is: mm along a prismatic joint, degrees about a revolute one.
    pub value: f64,
    /// What the setup says: a number, or touching two faces; None for where the model has it.
    pub state: Option<JointState>,
}

/// A node of a setup's assembly, placed: the root is the machine's, below it the nodes of its model,
/// then the occurrences grouped under it (an occurrence's own root has an empty path). The one tree the setup's
/// drawing, picking, tree and inspector read.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NodeOutline {
    pub node: NodeRef,
    pub name: String,
    /// Its occurrence's model's categories; none for an occurrence of a box or of nothing.
    #[serde(default)]
    pub categories: Vec<Category>,
    /// An occurrence's root: the model it is an occurrence of, by id, and what that model is found by (the
    /// domain's `model_key` of its name); None for a box, the work origin, or a node below a root.
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub key: Option<String>,
    /// An occurrence's root: where its relation puts it; None for the machine and a node below a root.
    #[serde(default)]
    pub relation: Option<Relation>,
    /// Its frame in table coordinates; None where the setup cannot place it (`problems` say why).
    pub world: Option<Frame3>,
    /// How sure its place is.
    pub position_basis: PositionBasis,
    pub mesh: Option<MeshOutline>,
    /// How it is drawn: as its occurrence's colour and stock material make it, or in its model's own
    /// material; None for a library material (`material`) or none (its mesh's own colours).
    pub finish: Option<Finish>,
    /// The Materials library's material it is drawn in, by id, which whoever draws it looks up.
    #[serde(default)]
    pub appearance: Option<String>,
    /// How its box's top is drawn where that differs from the rest: a PCB blank's copper.
    #[serde(default)]
    pub top: Option<Finish>,
    /// Its box, holding its mesh and the nodes below it, in its own frame.
    pub bounding_box: Option<BoundingBox>,
    /// Its body, in its own frame: its mesh's exact geometry, else its box's box body
    /// (`Geometry::box_body`); None without a box. Not sent: what reads it is in the process.
    #[serde(skip)]
    pub body: Option<Arc<Geometry>>,
    /// Its Origin, in table coordinates.
    pub origin: Option<[f64; 3]>,
    /// Its named points, its occurrence's in place of its model's of the same id.
    pub points: Vec<NodePoint>,
    /// The straight edges of its body's top on the bed, an occurrence's root's that stands flat (the
    /// stock's, a fixture's), which an outline or an inspection picks; none for the rest.
    #[serde(default)]
    pub edges: Vec<EdgeOutline>,
    pub joint: Option<JointOutline>,
    /// Its occurrence's flags: suppressed, grounded, and cut by the tool.
    pub suppressed: bool,
    pub grounded: bool,
    pub machinable: bool,
    /// What the setup cannot place of it, each said; the problems that name no one node are on
    /// the root.
    pub problems: Vec<String>,
    pub children: Vec<NodeOutline>,
}

/// An edge of a node's body's top: which, what it is called ("Stock · front"), and its ends in
/// table coordinates, its top to its left.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EdgeOutline {
    pub edge: GeometryRef,
    pub label: String,
    pub start: [f64; 3],
    pub end: [f64; 3],
}

/// A point of a setup a relation can name: which, its name ("Bed: Dowel hole 1"), and where it
/// is and which way it faces in table coordinates.
#[derive(Clone, Debug, PartialEq)]
pub struct RelationPoint {
    pub point: GeometryRef,
    pub name: String,
    pub position: [f64; 3],
    pub direction: Option<[f64; 3]>,
}

impl NodeOutline {
    /// The node `node` at or below it.
    pub fn find(&self, node: &NodeRef) -> Option<&NodeOutline> {
        if self.node == *node {
            return Some(self);
        }
        self.children.iter().find_map(|child| child.find(node))
    }

    /// The roots of the occurrences at or below it, in the tree's order.
    pub fn uses(&self) -> Vec<&NodeOutline> {
        let mut found: Vec<&NodeOutline> = self.node.node.is_root().then_some(self).into_iter().collect();
        for child in &self.children {
            found.extend(child.uses());
        }
        found
    }

    /// The fixtures' occurrences at or below it.
    pub fn fixtures(&self) -> Vec<&NodeOutline> {
        self.uses().into_iter().filter(|member| member.is(Category::Fixture)).collect()
    }

    /// Whether its occurrence's model is tagged `category`.
    pub fn is(&self, category: Category) -> bool {
        self.categories.contains(&category)
    }

    /// The point a jointed node touches with: its first point that faces a way (a jaw's face).
    pub fn touching_point(&self) -> Option<OwnRef> {
        let point = self.points.iter().find(|held| held.point.direction.is_some())?;
        Some(OwnRef { node: self.node.node.clone(), entity: Entity::Point(point.point.id.clone()) })
    }

    /// The entities of a placed node's body a relation can name, where they are and which way
    /// they face (`Geometry::spot`): a box body's corners, edges and faces by where they are on
    /// the box ("Stock: Front Left Top"); an exact body's planes and cylinders ("Part: Face 4").
    pub fn body_points(&self) -> Vec<RelationPoint> {
        let (Some(world), Some(body)) = (self.world, self.body.as_ref()) else { return Vec::new() };
        let boxed = self.bounding_box.is_some_and(|bounds| *body.as_ref() == Geometry::box_body(&bounds));
        let entities: Vec<Entity> = match boxed {
            true => (0..8)
                .map(Entity::Vertex)
                .chain((0..12).map(Entity::Edge))
                .chain((0..6).map(Entity::Face))
                .collect(),
            false => (0..body.faces.len() as u32)
                .filter(|face| {
                    matches!(
                        body.faces[*face as usize].surface,
                        Surface::Plane { .. } | Surface::CylindricalSurface { .. }
                    )
                })
                .map(Entity::Face)
                .collect(),
        };
        entities
            .into_iter()
            .filter_map(|entity| {
                let (at, axis) = body.spot(&entity)?;
                let what = match boxed {
                    true => box_entity_name(&entity).unwrap_or_else(|| entity.to_string()),
                    false => entity.to_string(),
                };
                Some(RelationPoint {
                    name: format!("{}: {what}", self.name),
                    position: world.apply(at),
                    direction: axis.map(|axis| world.turn(axis)),
                    point: GeometryRef::new(&self.node, entity),
                })
            })
            .collect()
    }

    /// What a relation of the occurrence `except` can name, in the tree's order: the Origin and the
    /// named points of every other occurrence's nodes, and the body entities (`body_points`) of the occurrences
    /// `boxed` (a setup's stock and part).
    pub fn relation_points(&self, except: &NodeId, boxed: &[&NodeId]) -> Vec<RelationPoint> {
        fn walk(node: &NodeOutline, except: &NodeId, boxed: &[&NodeId], out: &mut Vec<RelationPoint>) {
            if node.node.occurrence != *except {
                out.extend(node.origin.map(|at| RelationPoint {
                    point: GeometryRef::new(&node.node, Entity::Origin),
                    name: format!("{}: Origin", node.name),
                    position: at,
                    direction: None,
                }));
                out.extend(node.points.iter().map(|held| RelationPoint {
                    point: GeometryRef::new(&node.node, Entity::Point(held.point.id.clone())),
                    name: format!("{}: {}", node.name, held.point.name),
                    position: held.point.position,
                    direction: held.point.direction,
                }));
                if node.node.node.is_root() && boxed.contains(&&node.node.occurrence) {
                    out.extend(node.body_points());
                }
            }
            for child in &node.children {
                walk(child, except, boxed, out);
            }
        }
        let mut out = Vec::new();
        walk(self, except, boxed, &mut out);
        out
    }
}
