//! A resolved setup (`resolve`) and what everything reads of it: every node's frame in the
//! machine's coordinates (MCS) and how sure it is, its points, its box, the solids drawn and
//! collided, and any frame or point in any node's coordinates (the work origin's: WCS).

use std::collections::BTreeMap;
use std::sync::Arc;

use super::node::MeshSource;
use super::path::{NodeId, NodeRef};
use super::point::{GeometryRef, Point};
use super::problem::Problem;
use super::use_::PositionBasis;
use crate::geometry::rotation::{Frame3, round_nm};
use crate::materials::material::MaterialRef;
use crate::models::geometry::{Entity, Geometry};
use crate::models::model::{BoundingBox, ModelRef, bounds_in};
use crate::primitives::Point3;

/// A point where the setup has it: in MCS, or the frame a query asks for; its direction there,
/// where it has one; how sure.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResolvedPoint {
    pub position: Point3,
    pub direction: Option<Point3>,
    pub position_basis: PositionBasis,
}

/// A named point of a node and how sure its place is: its position and direction in MCS where
/// the setup resolves it, in the table's coordinates where the outline shows it.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct NodePoint {
    pub point: Point,
    pub position_basis: PositionBasis,
}

/// A node of a setup, placed.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedNode {
    pub node: NodeRef,
    pub name: String,
    /// Its frame in MCS.
    pub world: Frame3,
    pub position_basis: PositionBasis,
    pub mesh: Option<MeshSource>,
    /// Its own material, in place of its model's (`Node::material`).
    pub appearance: Option<MaterialRef>,
    /// Its box, holding its mesh and the nodes below it where they are, in its own frame; None
    /// where it draws nothing and has nothing below it.
    pub bounding_box: Option<BoundingBox>,
    /// Its body, in its own frame: its mesh's exact geometry where it has one, else the box body
    /// of its box (`Geometry::box_body`); None where it has no box.
    pub body: Option<Arc<Geometry>>,
    /// Its named points, its occurrence's in place of its model's of the same id, in MCS.
    pub points: Vec<NodePoint>,
    /// Where its joint is; None where it has none.
    pub joint: Option<f64>,
    /// Its occurrence's flags.
    pub suppressed: bool,
    pub machinable: bool,
}

/// What a node draws and is solid in, where it is.
#[derive(Debug, Clone, PartialEq)]
pub struct Solid {
    pub node: NodeRef,
    pub mesh: ModelRef,
    /// Where its mesh is in MCS: a mesh point `p` is at `mesh_frame.apply(p)`.
    pub mesh_frame: Frame3,
    /// Its node's frame in MCS.
    pub world: Frame3,
    /// The boxes it is solid in, in its node's frame.
    pub collision_boxes: Vec<BoundingBox>,
    pub machinable: bool,
}

/// What a mated use's mates leave free: the frame its `dof_offset` is applied in (the seat frame of the
/// face it rests on, in MCS), the axes of that frame it may move along, and whether it may turn
/// about its Z.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DegreesOfFreedom {
    pub frame: Frame3,
    pub moves: [bool; 3],
    pub turns: bool,
}

/// A setup, resolved: its nodes, occurrences before the occurrences grouped below them and each occurrence's model's
/// nodes parents first, what each mated use's mates leave free, and what could not be resolved.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Resolved {
    pub(crate) nodes: Vec<ResolvedNode>,
    pub(crate) index: BTreeMap<NodeRef, usize>,
    pub(crate) freedoms: BTreeMap<NodeId, DegreesOfFreedom>,
    pub(crate) wcs: Option<NodeId>,
    pub(crate) stock: Option<NodeId>,
    pub(crate) part: Option<NodeId>,
    pub(crate) problems: Vec<Problem>,
}

impl Resolved {
    pub fn nodes(&self) -> &[ResolvedNode] {
        &self.nodes
    }

    /// What it could not resolve, each once.
    pub fn problems(&self) -> &[Problem] {
        &self.problems
    }

    pub fn node(&self, node: &NodeRef) -> Result<&ResolvedNode, Problem> {
        self.index
            .get(node)
            .and_then(|index| self.nodes.get(*index))
            .ok_or_else(|| Problem::Unresolved { node: node.clone() })
    }

    /// A node's frame in MCS.
    pub fn frame(&self, node: &NodeRef) -> Result<Frame3, Problem> {
        self.node(node).map(|resolved| resolved.world)
    }

    /// A node's frame in another's (the stock's in the work origin's: in WCS), its origin to the
    /// nanometre.
    pub fn frame_in(&self, node: &NodeRef, of: &NodeRef) -> Result<Frame3, Problem> {
        let frame = self.frame(of)?.inverse().compose(&self.frame(node)?);
        Ok(frame.with_origin(frame.origin.map(round_nm)))
    }

    /// What the mates of the occurrence `id` leave free; None for an occurrence placed otherwise.
    pub fn freedom(&self, id: &NodeId) -> Option<&DegreesOfFreedom> {
        self.freedoms.get(id)
    }

    /// The work origin: the root of the occurrence the setup names.
    pub fn wcs(&self) -> Result<NodeRef, Problem> {
        self.wcs.as_ref().map(NodeRef::root).ok_or(Problem::NoWorkOrigin)
    }

    /// The stock: the root of the occurrence the setup names.
    pub fn stock(&self) -> Result<NodeRef, Problem> {
        self.stock.as_ref().map(NodeRef::root).ok_or(Problem::NoStock)
    }

    /// The part: the root of the occurrence the setup names; None for a setup without one.
    pub fn part(&self) -> Option<NodeRef> {
        self.part.as_ref().map(NodeRef::root)
    }

    /// Where an entity of the setup is in MCS (`Geometry::spot`): a node's named point, a face,
    /// an edge or a vertex of its body, or its Origin.
    pub fn point(&self, point: &GeometryRef) -> Result<ResolvedPoint, Problem> {
        let node = self.node(&point.node_ref())?;
        let missing = || Problem::MissingPoint { point: point.clone() };
        match &point.entity {
            Entity::Point(id) => {
                let found =
                    node.points.iter().find(|resolved| resolved.point.id == *id).ok_or_else(missing)?;
                Ok(ResolvedPoint {
                    position: found.point.position,
                    direction: found.point.direction,
                    position_basis: found.position_basis,
                })
            }
            Entity::Origin => Ok(ResolvedPoint {
                position: node.world.origin,
                direction: None,
                position_basis: node.position_basis,
            }),
            entity => {
                let body = node.body.as_ref().ok_or_else(|| Problem::NoBox { node: point.node_ref() })?;
                let (at, axis) = body.spot(entity).ok_or_else(missing)?;
                Ok(ResolvedPoint {
                    position: node.world.apply(at),
                    direction: axis.map(|axis| node.world.turn(axis)),
                    position_basis: node.position_basis,
                })
            }
        }
    }

    /// Where an entity of the setup is in a node's coordinates (in the work origin's: WCS), to the
    /// nanometre.
    pub fn point_in(&self, point: &GeometryRef, of: &NodeRef) -> Result<ResolvedPoint, Problem> {
        let spot = self.point(point)?;
        let frame = self.node(of)?;
        Ok(ResolvedPoint {
            position: frame.world.local(spot.position).map(round_nm),
            direction: spot.direction.map(|axis| frame.world.unturn(axis)),
            position_basis: spot.position_basis.least(frame.position_basis),
        })
    }

    /// A node's named points, in MCS.
    pub fn points(&self, node: &NodeRef) -> Result<&[NodePoint], Problem> {
        self.node(node).map(|resolved| resolved.points.as_slice())
    }

    /// The box that holds a node and what is below it, along MCS's axes.
    pub fn bounds(&self, node: &NodeRef) -> Result<BoundingBox, Problem> {
        let resolved = self.node(node)?;
        let bounds = resolved.bounding_box.ok_or_else(|| Problem::NoBox { node: node.clone() })?;
        Ok(bounds_in(&bounds, &resolved.world))
    }

    /// The box that holds a node and what is below it, along another node's axes, in its
    /// coordinates (the stock's on the table).
    pub fn bounds_in(&self, node: &NodeRef, of: &NodeRef) -> Result<BoundingBox, Problem> {
        let resolved = self.node(node)?;
        let bounds = resolved.bounding_box.ok_or_else(|| Problem::NoBox { node: node.clone() })?;
        Ok(bounds_in(&bounds, &self.frame(of)?.inverse().compose(&resolved.world)))
    }

    /// What the unsuppressed occurrences draw and are solid in, node by node.
    pub fn solids(&self) -> Vec<Solid> {
        self.nodes
            .iter()
            .filter(|resolved| !resolved.suppressed)
            .filter_map(|resolved| {
                let mesh = resolved.mesh.as_ref()?;
                Some(Solid {
                    node: resolved.node.clone(),
                    mesh: mesh.source.clone(),
                    mesh_frame: resolved.world.compose(&mesh.frame),
                    world: resolved.world,
                    collision_boxes: mesh.solids(),
                    machinable: resolved.machinable,
                })
            })
            .collect()
    }
}
