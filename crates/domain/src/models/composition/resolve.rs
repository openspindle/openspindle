//! The one resolver: where every occurrence, every node of its model and every point of a setup is, in
//! the machine's coordinates (MCS), the frame of the setup's root use.
//!
//! Each occurrence is solved once, when something first needs it: its relation against the members it
//! names, so in dependency order; a member that needs itself through others is a cycle. Within
//! an occurrence's model, a node's frame in its parent is its mount (or the occurrence's pose for it) and then
//! its joint at the occurrence's state, `Touch` states solved against the members they name. How sure
//! a node is, is the least along everything it was placed by.
//!
//! Mates are solved in closed form, by what each combination holds; `dof_offset` places the occurrence along
//! what is left, in the seat frame of the face it rests on (its origin at the other's point,
//! its Z the other's normal, its X the other node's axis least along that normal):
//!
//! | Constraints                                       | the DOF offset may                 |
//! |---------------------------------------------------|------------------------------------|
//! | Coplanar (primary)                                | move in X and Y, turn about Z      |
//! | Coplanar (primary) + Concentric                   | turn about Z (about the pin)       |
//! | Coplanar (primary) + Concentric ×2                | nothing: the pins fit their holes  |
//! | Coplanar (primary) + Coplanar (secondary)         | move in Y, along the edge          |
//! | Coplanar (primary) + Coplanar (secondary) ×2      | nothing                            |
//! | Coincident + Coplanar (primary + secondary)       | nothing                            |
//!
//! With a primary and a secondary coplanar, the seat frame's X is across the side face (along the other's
//! normal), its origin on both faces level with the other's side point, so at 0 the two side
//! points are level along the edge. Pins are concentric with their holes along the face's
//! normal. Anything else, or mates that disagree, is a `Problem`; nothing is put at 0.

use std::borrow::Cow;
use std::cell::OnceCell;
use std::collections::BTreeMap;
use std::sync::Arc;

use super::assembly::Assembly;
use super::joint::{JointMotion, JointState};
use super::model::ModelSource;
use super::node::Node;
use super::path::{NodeId, NodePath, NodeRef};
use super::point::{GeometryRef, OwnRef, Point};
use super::problem::Problem;
use super::query::{DegreesOfFreedom, NodePoint, Resolved, ResolvedNode, ResolvedPoint};
use super::relation::{Constraint, ConstraintKind, Datum, Relation};
use super::use_::{Occurrence, OccurrenceSource, PositionBasis};
use crate::geometry::rotation::{Frame3, Misfit, SEAT_TOLERANCE, fit_about_z};
use crate::geometry::vec3::{cross, dot, length, minus, plus, scaled, unit};
use crate::materials::material::MaterialRef;
use crate::models::geometry::{Entity, Geometry};
use crate::models::model::{BoundingBox, box_corners, points_bounds};
use crate::primitives::Point3;

/// How far apart two points or faces the mates make the same may be, mm.
pub const MATE_TOLERANCE: f64 = SEAT_TOLERANCE;

/// How far from the same two directions the mates make the same may be: the sine of the angle
/// between them (0.01 mm over 100 mm).
pub const AXIS_TOLERANCE: f64 = 1e-4;

/// The setup, resolved with the models `models` gives.
pub fn resolve(setup: &Assembly, models: &dyn ModelSource) -> Resolved {
    let members: BTreeMap<&NodeId, Member> =
        setup.occurrences().into_iter().map(|member| (&member.id, Member::new(member, models))).collect();
    let mut solver = Solver {
        root: &setup.machine.id,
        members: &members,
        frames: BTreeMap::new(),
        freedoms: BTreeMap::new(),
        joints: BTreeMap::new(),
        stack: Vec::new(),
        sizing: Vec::new(),
    };
    let mut resolved = Resolved {
        wcs: setup.wcs.clone(),
        stock: setup.stock.clone(),
        part: setup.part.clone(),
        ..Resolved::default()
    };
    for member in setup.occurrences() {
        solver.collect(member, &mut resolved);
    }
    resolved.freedoms = solver.freedoms;
    resolved
}

/// An occurrence and its model's root.
struct Member<'a> {
    use_: &'a Occurrence,
    root: Root<'a>,
}

/// An occurrence's model's root: there from the start, or sized when something first needs it, once the
/// node it holds is there (`Solver::node`).
enum Root<'a> {
    Ready(Result<Cow<'a, Node>, Problem>),
    Around { of: &'a NodeRef, low: Point3, high: Point3, sized: OnceCell<Result<Node, Problem>> },
}

impl<'a> Member<'a> {
    fn new(use_: &'a Occurrence, models: &'a dyn ModelSource) -> Self {
        let root = match &use_.model {
            OccurrenceSource::RelativeBox { of, low, high } => {
                Root::Around { of, low: *low, high: *high, sized: OnceCell::new() }
            }
            _ => Root::Ready(Self::ready(use_, models)),
        };
        Self { use_, root }
    }

    fn ready(use_: &'a Occurrence, models: &'a dyn ModelSource) -> Result<Cow<'a, Node>, Problem> {
        match &use_.model {
            OccurrenceSource::Model { id } => models
                .model(id)
                .map(|model| Cow::Borrowed(&model.root))
                .ok_or_else(|| Problem::MissingModel { use_id: use_.id.clone(), model: id.clone() }),
            OccurrenceSource::FixedBox { size } => Ok(Cow::Owned(Node::box_of("box", &use_.name, *size))),
            OccurrenceSource::RelativeBox { of, .. } => Err(Problem::NoBox { node: of.clone() }),
            OccurrenceSource::CoordinateSystem => Ok(Cow::Owned(Node::empty("origin", &use_.name))),
        }
    }
}

/// A frame and how sure it is.
#[derive(Debug, Clone, Copy)]
struct Placement {
    frame: Frame3,
    certainty: PositionBasis,
}

impl Placement {
    const KNOWN: Placement = Placement { frame: Frame3::IDENTITY, certainty: PositionBasis::Nominal };

    /// `inner`, a placement in this one, in the frame this one is in.
    fn then(self, inner: Placement) -> Placement {
        Placement {
            frame: self.frame.compose(&inner.frame),
            certainty: self.certainty.least(inner.certainty),
        }
    }
}

/// A point in some frame, its direction there, its node's frame there and how sure it is.
#[derive(Debug, Clone, Copy)]
struct Located {
    at: Point3,
    axis: Option<Point3>,
    axes: Frame3,
    certainty: PositionBasis,
}

/// Where a joint is and how sure.
#[derive(Debug, Clone, Copy)]
struct JointValue {
    value: f64,
    certainty: PositionBasis,
}

impl JointValue {
    const ZERO: JointValue = JointValue { value: 0.0, certainty: PositionBasis::Nominal };
}

enum Slot<T> {
    Solving,
    Done(Result<T, Problem>),
}

struct Solver<'s, 'a> {
    root: &'a NodeId,
    members: &'s BTreeMap<&'a NodeId, Member<'a>>,
    frames: BTreeMap<NodeId, Slot<Placement>>,
    /// What each mated use's mates leave free, as it was solved.
    freedoms: BTreeMap<NodeId, DegreesOfFreedom>,
    joints: BTreeMap<NodeRef, Slot<JointValue>>,
    /// The occurrences being solved, outermost first, which a cycle is named by.
    stack: Vec<NodeId>,
    /// The occurrences being sized around a node, outermost first, which a cycle is named by.
    sizing: Vec<NodeId>,
}

impl<'s, 'a> Solver<'s, 'a> {
    /// The occurrence `id`, which `asker` names.
    fn member(&self, asker: &NodeId, id: &NodeId) -> Result<&'s Member<'a>, Problem> {
        self.members.get(id).ok_or_else(|| Problem::MissingUse { use_id: asker.clone(), other: id.clone() })
    }

    /// The occurrence `id` and the node `path` of its model.
    fn node(&mut self, id: &NodeId, path: &NodePath) -> Result<(&'s Occurrence, &'s Node), Problem> {
        let member = self.member(id, id)?;
        let root: &'s Node = match &member.root {
            Root::Ready(root) => root.as_ref().map_err(Clone::clone)?,
            Root::Around { of, low, high, sized } => {
                if self.sizing.contains(id) {
                    return Err(Problem::Cycle { uses: self.sizing.clone() });
                }
                sized
                    .get_or_init(|| {
                        self.sizing.push(id.clone());
                        let node = self.around(member.use_, of, *low, *high);
                        self.sizing.pop();
                        node
                    })
                    .as_ref()
                    .map_err(Clone::clone)?
            }
        };
        let node =
            root.at(path).ok_or_else(|| Problem::MissingNode { node: NodeRef::new(id, path.clone()) })?;
        Ok((member.use_, node))
    }

    fn cycle(&self, id: &NodeId) -> Problem {
        let start = self.stack.iter().position(|other| other == id).unwrap_or(0);
        let mut uses: Vec<NodeId> = Vec::new();
        for other in &self.stack[start..] {
            if uses.last() != Some(other) {
                uses.push(other.clone());
            }
        }
        Problem::Cycle { uses }
    }

    /// What `asker` reports when an occurrence it names could not be solved: the cycle it is in, a
    /// point or node of it that is missing, else that it needs it.
    fn needs(asker: &NodeId, other: &NodeId, problem: Problem) -> Problem {
        match problem {
            Problem::Cycle { ref uses } if uses.contains(asker) => problem,
            Problem::MissingPoint { .. } | Problem::MissingNode { .. } | Problem::NoBox { .. } => problem,
            _ => Problem::Needs { use_id: asker.clone(), other: other.clone() },
        }
    }

    /// The frame of the occurrence `id`'s model's root in MCS.
    fn use_frame(&mut self, id: &NodeId) -> Result<Placement, Problem> {
        match self.frames.get(id) {
            Some(Slot::Done(result)) => return result.clone(),
            Some(Slot::Solving) => return Err(self.cycle(id)),
            None => {}
        }
        let member = self.member(id, id)?;
        let result = match &member.use_.relation {
            None if member.use_.id == *self.root => {
                Ok(Placement { frame: Frame3::IDENTITY, certainty: member.use_.position_basis })
            }
            None => Err(Problem::NoRelation { use_id: id.clone() }),
            Some(relation) => {
                self.frames.insert(id.clone(), Slot::Solving);
                self.stack.push(id.clone());
                let solved = self.relation(id, relation);
                self.stack.pop();
                solved.map(|placed| Placement {
                    certainty: placed.certainty.least(member.use_.position_basis),
                    ..placed
                })
            }
        };
        self.frames.insert(id.clone(), Slot::Done(result.clone()));
        result
    }

    /// Where the occurrence `id`'s relation puts its model's root, in MCS.
    fn relation(&mut self, id: &NodeId, relation: &Relation) -> Result<Placement, Problem> {
        match relation {
            Relation::Joint { to: on, origin: by, offset } => {
                let on = self.other(id, on)?;
                let by = self.own(id, by)?;
                let frame =
                    on.axes.with_origin(on.at).compose(offset).compose(&by.axes.with_origin(by.at).inverse());
                Ok(Placement { frame, certainty: on.certainty.least(by.certainty) })
            }
            Relation::Constrained { constraints: mates, dof_offset: free } => {
                let mut pairs = Vec::new();
                for (index, mate) in mates.iter().enumerate() {
                    let own = self.own(id, mate.own())?;
                    let other = self.other(id, mate.other())?;
                    pairs.push(Pair { kind: mate.kind(), index, own, other });
                }
                let certainty = pairs.iter().fold(PositionBasis::Nominal, |sure, pair| {
                    sure.least(pair.own.certainty).least(pair.other.certainty)
                });
                let (frame, freedom) =
                    solve_mates(&pairs, free).map_err(|misplaced| misplaced.problem(id, mates))?;
                self.freedoms.insert(id.clone(), freedom);
                Ok(Placement { frame, certainty })
            }
        }
    }

    /// A point of the occurrence `id`'s own model, in the occurrence's frame.
    fn own(&mut self, id: &NodeId, own: &OwnRef) -> Result<Located, Problem> {
        let local = self.local(id, &NodePath::root(), &own.node)?;
        let spot = self.point_on(id, &own.node, &own.entity)?;
        Ok(Located {
            at: local.frame.apply(spot.position),
            axis: spot.direction.map(|axis| local.frame.turn(axis)),
            axes: local.frame,
            certainty: local.certainty.least(spot.position_basis),
        })
    }

    /// A point of another member that `asker` names, in MCS.
    fn other(&mut self, asker: &NodeId, point: &GeometryRef) -> Result<Located, Problem> {
        let other = &point.occurrence;
        self.member(asker, other)?;
        let frame = self.use_frame(other).map_err(|problem| Self::needs(asker, other, problem))?;
        let own = OwnRef::new(point.node.clone(), point.entity.clone());
        let located = self.own(other, &own).map_err(|problem| Self::needs(asker, other, problem))?;
        Ok(Located {
            at: frame.frame.apply(located.at),
            axis: located.axis.map(|axis| frame.frame.turn(axis)),
            axes: frame.frame.compose(&located.axes),
            certainty: frame.certainty.least(located.certainty),
        })
    }

    /// The node `to` of the occurrence `id`'s model in the frame of the node `from` above it: each
    /// node's mount, or the occurrence's pose for it, then its joint where the occurrence has it.
    fn local(&mut self, id: &NodeId, from: &NodePath, to: &NodePath) -> Result<Placement, Problem> {
        let (use_, mut node) = self.node(id, from)?;
        if !to.starts_with(from) {
            return Err(Problem::MissingNode { node: NodeRef::new(id, to.clone()) });
        }
        let mut placement = Placement::KNOWN;
        for depth in from.ids().len()..to.ids().len() {
            let step = to.prefix(depth + 1);
            node = node
                .child(&to.ids()[depth])
                .ok_or_else(|| Problem::MissingNode { node: NodeRef::new(id, step.clone()) })?;
            let value = self.joint_value(id, &step, node)?;
            let mount = use_.transform_overrides.get(&step).copied().unwrap_or(node.transform);
            placement = placement.then(Placement {
                frame: mount.compose(&node.joint.frame(value.value)),
                certainty: value.certainty,
            });
        }
        Ok(placement)
    }

    /// The node `path` of the occurrence `id`'s model in MCS.
    fn world(&mut self, id: &NodeId, path: &NodePath) -> Result<Placement, Problem> {
        let frame = self.use_frame(id)?;
        Ok(frame.then(self.local(id, &NodePath::root(), path)?))
    }

    /// Where the occurrence `id` has the joint of its node `path` (`node`); at 0 where it gives no state.
    fn joint_value(&mut self, id: &NodeId, path: &NodePath, node: &Node) -> Result<JointValue, Problem> {
        let (use_, _) = self.node(id, path)?;
        let Some(state) = use_.joints.get(path) else { return Ok(JointValue::ZERO) };
        if node.joint.is_rigid() {
            return Ok(JointValue::ZERO);
        }
        let (own, other) = match state {
            JointState::Value { value } => {
                return Ok(JointValue { value: *value, certainty: PositionBasis::Nominal });
            }
            JointState::Contact { own, other } => (own, other),
        };
        let key = NodeRef::new(id, path.clone());
        match self.joints.get(&key) {
            Some(Slot::Done(result)) => return result.clone(),
            Some(Slot::Solving) => return Err(self.cycle(id)),
            None => {}
        }
        self.joints.insert(key.clone(), Slot::Solving);
        self.stack.push(id.clone());
        let result = self.touch(id, path, node, own, other);
        self.stack.pop();
        self.joints.insert(key, Slot::Done(result.clone()));
        result
    }

    /// The slide that puts `own` (of the node `path` or below it) in the plane of `other`.
    fn touch(
        &mut self,
        id: &NodeId,
        path: &NodePath,
        node: &Node,
        own: &OwnRef,
        other: &GeometryRef,
    ) -> Result<JointValue, Problem> {
        let at = || NodeRef::new(id, path.clone());
        let JointMotion::Slider { axis, .. } = node.joint else {
            return Err(Problem::TouchTurns { node: at() });
        };
        let Some(parent) = path.parent() else { return Err(Problem::NotAJoint { node: at() }) };
        if !own.node.starts_with(path) {
            return Err(Problem::TouchUnmoved { node: at() });
        }
        let (use_, _) = self.node(id, path)?;
        let mount = use_.transform_overrides.get(path).copied().unwrap_or(node.transform);
        let parent = self.world(id, &parent)?;
        let at_zero = parent.frame.compose(&mount);
        let below = self.local(id, path, &own.node)?;
        let spot = self.point_on(id, &own.node, &own.entity)?;
        let start = at_zero.compose(&below.frame).apply(spot.position);
        let direction = at_zero.turn(axis);
        let target = self.other(id, other)?;
        let normal = target.axis.map(unit).unwrap_or(direction);
        let along = dot(normal, direction);
        if along.abs() < AXIS_TOLERANCE {
            return Err(Problem::TouchParallel { node: at() });
        }
        Ok(JointValue {
            value: dot(normal, minus(target.at, start)) / along,
            certainty: parent
                .certainty
                .least(below.certainty)
                .least(spot.position_basis)
                .least(target.certainty),
        })
    }

    /// Where `entity` of the node `path` of the occurrence `id`'s model is, in the node's frame: the
    /// use's point of that id, else the model's; a face, an edge or a vertex of its body; or its
    /// Origin.
    fn point_on(&mut self, id: &NodeId, path: &NodePath, entity: &Entity) -> Result<ResolvedPoint, Problem> {
        let missing = || Problem::MissingPoint {
            point: GeometryRef { occurrence: id.clone(), node: path.clone(), entity: entity.clone() },
        };
        let (use_, node) = self.node(id, path)?;
        match entity {
            Entity::Point(name) => {
                if let Some(own) = use_.point(path, name) {
                    return Ok(ResolvedPoint {
                        position: own.point.position,
                        direction: own.point.direction,
                        position_basis: own.position_basis,
                    });
                }
                let found = node.point(name).ok_or_else(missing)?;
                Ok(ResolvedPoint {
                    position: found.position,
                    direction: found.direction,
                    position_basis: PositionBasis::Nominal,
                })
            }
            Entity::Origin => Ok(ResolvedPoint {
                position: [0.0; 3],
                direction: None,
                position_basis: PositionBasis::Nominal,
            }),
            entity => {
                let (body, certainty) = self.body(id, path)?;
                let body = body.ok_or_else(|| Problem::NoBox { node: NodeRef::new(id, path.clone()) })?;
                let (at, axis) = body.spot(entity).ok_or_else(missing)?;
                Ok(ResolvedPoint { position: at, direction: axis, position_basis: certainty })
            }
        }
    }

    /// The body of the node `path`, in its frame: its mesh's exact geometry, placed by the mesh's
    /// frame, where it has one; else the box body of its box (`node_box`); None where it has no
    /// box.
    fn body(
        &mut self,
        id: &NodeId,
        path: &NodePath,
    ) -> Result<(Option<Arc<Geometry>>, PositionBasis), Problem> {
        let (_, node) = self.node(id, path)?;
        if let Some(mesh) = &node.mesh
            && let Some(geometry) = &mesh.geometry
        {
            let body = match mesh.frame == Frame3::IDENTITY {
                true => geometry.clone(),
                false => Arc::new(geometry.placed(&mesh.frame)),
            };
            return Ok((Some(body), PositionBasis::Nominal));
        }
        let (bounds, certainty) = self.node_box(id, path)?;
        Ok((bounds.map(|bounds| Arc::new(Geometry::box_body(&bounds))), certainty))
    }

    /// The plain box of `member`, sized around the node `of` (`OccurrenceSource::Around`).
    fn around(
        &mut self,
        member: &Occurrence,
        of: &NodeRef,
        low: Point3,
        high: Point3,
    ) -> Result<Node, Problem> {
        let (bounds, _) = self
            .node_box(&of.occurrence, &of.node)
            .map_err(|problem| Self::needs(&member.id, &of.occurrence, problem))?;
        let bounds = bounds.ok_or_else(|| Problem::NoBox { node: of.clone() })?;
        let size = [0, 1, 2].map(|axis| bounds.max[axis] - bounds.min[axis] + low[axis] + high[axis]);
        Ok(Node::box_of("box", &member.name, size))
    }

    /// The box holding the node `path`'s mesh and the nodes below it where the occurrence has them, in
    /// the node's frame; None where there is nothing.
    fn node_box(
        &mut self,
        id: &NodeId,
        path: &NodePath,
    ) -> Result<(Option<BoundingBox>, PositionBasis), Problem> {
        let (_, node) = self.node(id, path)?;
        let mut corners: Vec<Point3> =
            node.mesh.iter().flat_map(|mesh| box_corners(&mesh.bounding_box)).collect();
        let mut certainty = PositionBasis::Nominal;
        for child in &node.children {
            let step = path.child(&child.id);
            let (bounds, sure) = self.node_box(id, &step)?;
            let Some(bounds) = bounds else { continue };
            let local = self.local(id, path, &step)?;
            corners.extend(box_corners(&bounds).map(|corner| local.frame.apply(corner)));
            certainty = certainty.least(sure).least(local.certainty);
        }
        Ok(((!corners.is_empty()).then(|| points_bounds(&corners)), certainty))
    }

    /// The occurrence's nodes, resolved, into `resolved`, with what keeps any from it.
    fn collect(&mut self, member: &Occurrence, resolved: &mut Resolved) {
        let id = &member.id;
        let report = |resolved: &mut Resolved, problem: Problem| {
            if !resolved.problems.contains(&problem) {
                resolved.problems.push(problem);
            }
        };
        let frame = match self.use_frame(id) {
            Ok(frame) => frame,
            Err(problem) => return report(resolved, problem),
        };
        let root = match self.node(id, &NodePath::root()) {
            Ok((_, root)) => root,
            Err(problem) => return report(resolved, problem),
        };
        for path in member.joints.keys() {
            match root.at(path) {
                None => report(resolved, Problem::MissingNode { node: NodeRef::new(id, path.clone()) }),
                Some(node) if node.joint.is_rigid() => {
                    report(resolved, Problem::NotAJoint { node: NodeRef::new(id, path.clone()) })
                }
                Some(_) => {}
            }
        }
        for path in member.transform_overrides.keys() {
            match (path.is_root(), root.at(path)) {
                (true, _) => report(resolved, Problem::NotAJoint { node: NodeRef::root(id) }),
                (false, None) => {
                    report(resolved, Problem::MissingNode { node: NodeRef::new(id, path.clone()) })
                }
                (false, Some(_)) => {}
            }
        }
        for point in &member.points {
            if root.at(&point.node).is_none() {
                report(resolved, Problem::MissingNode { node: NodeRef::new(id, point.node.clone()) });
            }
        }
        for (path, node) in root.nodes() {
            let material = root.material_along(&path).cloned();
            match self.resolve_node(member, frame, &path, node, material) {
                Ok((placed, limit)) => {
                    if let Some(problem) = limit {
                        report(resolved, problem);
                    }
                    resolved.index.insert(placed.node.clone(), resolved.nodes.len());
                    resolved.nodes.push(placed);
                }
                Err(problem) => report(resolved, problem),
            }
        }
    }

    /// The node `path` of `member`'s model (`node`), drawn in `material`, placed, with its joint
    /// beyond its limits.
    fn resolve_node(
        &mut self,
        member: &Occurrence,
        frame: Placement,
        path: &NodePath,
        node: &Node,
        material: Option<MaterialRef>,
    ) -> Result<(ResolvedNode, Option<Problem>), Problem> {
        let id = &member.id;
        let at = NodeRef::new(id, path.clone());
        let world = frame.then(self.local(id, &NodePath::root(), path)?);
        let (bounds, _) = self.node_box(id, path)?;
        let (body, _) = self.body(id, path)?;
        let joint = match (node.joint.limits(), path.is_root()) {
            (Some(_), false) => Some(self.joint_value(id, path, node)?.value),
            _ => None,
        };
        let limit = match (node.joint.limits(), joint) {
            (Some((min, max)), Some(value))
                if value < min - MATE_TOLERANCE || value > max + MATE_TOLERANCE =>
            {
                Some(Problem::JointLimit { node: at.clone(), value, min, max })
            }
            _ => None,
        };
        let model_points = node.points.iter().map(|point| match member.point(path, &point.id) {
            Some(own) => (&own.point, own.position_basis),
            None => (point, PositionBasis::Nominal),
        });
        let use_points = member
            .points
            .iter()
            .filter(|own| own.node == *path && node.point(&own.point.id).is_none())
            .map(|own| (&own.point, own.position_basis));
        let points = model_points
            .chain(use_points)
            .map(|(point, certainty)| NodePoint {
                point: Point {
                    position: world.frame.apply(point.position),
                    direction: point.direction.map(|axis| world.frame.turn(axis)),
                    ..point.clone()
                },
                position_basis: certainty.least(world.certainty),
            })
            .collect();
        // An occurrence's root is named as the occurrence is.
        let name = match path.is_root() {
            true => member.name.clone(),
            false => node.name.clone(),
        };
        let placed = ResolvedNode {
            node: at,
            name,
            world: world.frame,
            position_basis: world.certainty,
            mesh: node.mesh.clone(),
            appearance: material,
            bounding_box: bounds,
            body,
            points,
            joint,
            suppressed: member.suppressed,
            machinable: member.machinable,
        };
        Ok((placed, limit))
    }
}

/// A mate's two points: its own, in the occurrence's frame, and the other member's, in MCS.
struct Pair {
    kind: ConstraintKind,
    index: usize,
    own: Located,
    other: Located,
}

/// Why mates do not place an occurrence.
enum Misplaced {
    Unsupported,
    NoAxis(usize),
    Free,
    Apart(usize, f64),
    Askew(usize),
    Parallel(usize),
    Seat(Misfit),
}

impl Misplaced {
    fn problem(self, id: &NodeId, mates: &[Constraint]) -> Problem {
        let use_id = id.clone();
        match self {
            Self::Unsupported => {
                Problem::Unsupported { use_id, mates: mates.iter().map(Constraint::kind).collect() }
            }
            Self::NoAxis(mate) => Problem::NoAxis { use_id, mate },
            Self::Free => Problem::Free { use_id },
            Self::Apart(mate, by) => Problem::Apart { use_id, mate, by },
            Self::Askew(mate) => Problem::Askew { use_id, mate },
            Self::Parallel(mate) => Problem::Parallel { use_id, mate },
            Self::Seat(misfit) => Problem::Seat { use_id, misfit },
        }
    }
}

/// What mates whose seat frame is `theirs` leave free: moving along `moves`, turning where
/// `turns`.
fn freedom(theirs: Frame3, moves: [bool; 3], turns: bool) -> DegreesOfFreedom {
    DegreesOfFreedom { frame: theirs, moves, turns }
}

/// The occurrence's frame in MCS that its mates put it at, `dof_offset` placing it along what they leave, and
/// what they leave.
fn solve_mates(pairs: &[Pair], free: &Frame3) -> Result<(Frame3, DegreesOfFreedom), Misplaced> {
    let of = |kind: ConstraintKind| pairs.iter().filter(|pair| pair.kind == kind).collect::<Vec<&Pair>>();
    let (points, pins, rests, sides) = (
        of(ConstraintKind::Coincident),
        of(ConstraintKind::Concentric),
        of(ConstraintKind::Coplanar(Datum::Primary)),
        of(ConstraintKind::Coplanar(Datum::Secondary)),
    );
    match (points.as_slice(), pins.as_slice(), rests.as_slice(), sides.as_slice()) {
        ([], [], [rest], []) => rests_on(rest, free),
        ([], [pin], [rest], []) => on_pin(rest, pin, free),
        ([], [first, second], [rest], []) => on_pins(rest, [first, second], free),
        ([], [], [rest], [side]) => {
            let moves = [false, true, false];
            held(free, moves, false)?;
            let (theirs, own) = edge_seats(rest, side)?;
            Ok((theirs.compose(free).compose(&own.inverse()), freedom(theirs, moves, false)))
        }
        ([], [], [rest], [first, second]) => against_two(rest, first, second, free),
        ([point], [], [rest], [side]) => at_point(point, rest, side, free),
        _ => Err(Misplaced::Unsupported),
    }
}

/// Whether `dof_offset` only moves along the axes `moves` and, where `turns`, turns about Z.
fn held(free: &Frame3, moves: [bool; 3], turns: bool) -> Result<(), Misplaced> {
    let moved = (0..3).any(|axis| !moves[axis] && free.origin[axis].abs() > MATE_TOLERANCE);
    let tilted = length(minus(free.z, [0.0, 0.0, 1.0])) > AXIS_TOLERANCE;
    let turned = length(minus(free.x, [1.0, 0.0, 0.0])) > AXIS_TOLERANCE;
    match moved || tilted || (turned && !turns) {
        true => Err(Misplaced::Free),
        false => Ok(()),
    }
}

/// A point's direction, a unit vector, which mate `index` needs.
fn direction(located: &Located, index: usize) -> Result<Point3, Misplaced> {
    located.axis.map(unit).ok_or(Misplaced::NoAxis(index))
}

/// Mate `index`'s axis `axis` is along the face normal `normal`.
fn square(axis: Point3, normal: Point3, index: usize) -> Result<(), Misplaced> {
    match length(cross(axis, normal)) > AXIS_TOLERANCE {
        true => Err(Misplaced::Askew(index)),
        false => Ok(()),
    }
}

/// The two faces' normals, own then other's.
fn normals(pair: &Pair) -> Result<(Point3, Point3), Misplaced> {
    Ok((direction(&pair.own, pair.index)?, direction(&pair.other, pair.index)?))
}

fn rests_on(rest: &Pair, free: &Frame3) -> Result<(Frame3, DegreesOfFreedom), Misplaced> {
    let moves = [true, true, false];
    held(free, moves, true)?;
    let (n, m) = normals(rest)?;
    let theirs = seat(rest.other.at, m, &rest.other.axes);
    let own = seat(rest.own.at, scaled(n, -1.0), &rest.own.axes);
    Ok((theirs.compose(free).compose(&own.inverse()), freedom(theirs, moves, true)))
}

fn on_pin(rest: &Pair, pin: &Pair, free: &Frame3) -> Result<(Frame3, DegreesOfFreedom), Misplaced> {
    held(free, [false; 3], true)?;
    let (n, m) = normals(rest)?;
    let (a, b) = normals(pin)?;
    square(a, n, pin.index)?;
    square(b, m, pin.index)?;
    let hole = minus(pin.other.at, scaled(m, dot(m, minus(pin.other.at, rest.other.at))));
    let peg = minus(pin.own.at, scaled(n, dot(n, minus(pin.own.at, rest.own.at))));
    let theirs = seat(hole, m, &rest.other.axes);
    let own = seat(peg, scaled(n, -1.0), &rest.own.axes);
    Ok((theirs.compose(free).compose(&own.inverse()), freedom(theirs, [false; 3], true)))
}

fn on_pins(rest: &Pair, pins: [&Pair; 2], free: &Frame3) -> Result<(Frame3, DegreesOfFreedom), Misplaced> {
    held(free, [false; 3], false)?;
    let (n, m) = normals(rest)?;
    for pin in pins {
        let (a, b) = normals(pin)?;
        square(a, n, pin.index)?;
        square(b, m, pin.index)?;
    }
    let theirs = seat(rest.other.at, m, &rest.other.axes);
    let own = seat(rest.own.at, scaled(n, -1.0), &rest.own.axes);
    let flat = |point: Point3| [point[0], point[1], 0.0];
    let pegs = pins.map(|pin| flat(own.local(pin.own.at)));
    let holes = pins.map(|pin| flat(theirs.local(pin.other.at)));
    let fit = fit_about_z(pegs, holes).map_err(Misplaced::Seat)?;
    Ok((theirs.compose(&fit).compose(&own.inverse()), freedom(theirs, [false; 3], false)))
}

fn against_two(
    rest: &Pair,
    first: &Pair,
    second: &Pair,
    free: &Frame3,
) -> Result<(Frame3, DegreesOfFreedom), Misplaced> {
    held(free, [false; 3], false)?;
    let (theirs, own) = edge_seats(rest, first)?;
    let placed = theirs.compose(&own.inverse());
    let (n, m) = normals(second)?;
    if length(plus(placed.turn(n), m)) > AXIS_TOLERANCE {
        return Err(Misplaced::Askew(second.index));
    }
    let along = dot(m, theirs.y);
    if along.abs() < AXIS_TOLERANCE {
        return Err(Misplaced::Parallel(second.index));
    }
    let slide = dot(m, minus(second.other.at, placed.apply(second.own.at))) / along;
    let frame = theirs.compose(&Frame3::at([0.0, slide, 0.0])).compose(&own.inverse());
    Ok((frame, freedom(theirs, [false; 3], false)))
}

fn at_point(
    point: &Pair,
    rest: &Pair,
    side: &Pair,
    free: &Frame3,
) -> Result<(Frame3, DegreesOfFreedom), Misplaced> {
    held(free, [false; 3], false)?;
    let (theirs, own) = edge_seats(rest, side)?;
    let turn = theirs.compose(&own.inverse()).axes();
    let frame = turn.with_origin(minus(point.other.at, turn.turn(point.own.at)));
    for pair in [rest, side] {
        let (_, m) = normals(pair)?;
        let apart = dot(m, minus(frame.apply(pair.own.at), pair.other.at));
        if apart.abs() > MATE_TOLERANCE {
            return Err(Misplaced::Apart(pair.index, apart));
        }
    }
    Ok((frame, freedom(theirs, [false; 3], false)))
}

/// The seat frames of a face resting on another and a side against another's: the other's
/// and the own, in the frames their points are in. Z along the other's face normal (the own's
/// opposed), X across the side face, the origin on both faces level with the side's point.
fn edge_seats(rest: &Pair, side: &Pair) -> Result<(Frame3, Frame3), Misplaced> {
    let (n1, m1) = normals(rest)?;
    let (n2, m2) = normals(side)?;
    if (dot(n1, n2) - dot(m1, m2)).abs() > AXIS_TOLERANCE {
        return Err(Misplaced::Askew(side.index));
    }
    let across_other = minus(m2, scaled(m1, dot(m1, m2)));
    let across_own = minus(n2, scaled(n1, dot(n1, n2)));
    if length(across_other) < AXIS_TOLERANCE || length(across_own) < AXIS_TOLERANCE {
        return Err(Misplaced::Parallel(side.index));
    }
    let x_other = unit(across_other);
    let x_own = scaled(unit(across_own), -1.0);
    let theirs = frame(edge_point(rest.other.at, m1, side.other.at, m2, x_other), x_other, m1);
    let own = frame(edge_point(rest.own.at, n1, side.own.at, n2, x_own), x_own, scaled(n1, -1.0));
    Ok((theirs, own))
}

/// The point on the face through `face` (normal `face_normal`) and the side through `side`
/// (normal `side_normal`), level with `side` along their edge: `side` moved along the face
/// normal and `across` (square to the edge).
fn edge_point(
    face: Point3,
    face_normal: Point3,
    side: Point3,
    side_normal: Point3,
    across: Point3,
) -> Point3 {
    let up = -dot(face_normal, minus(side, face));
    let over = -up * dot(side_normal, face_normal) / dot(side_normal, across);
    plus(side, plus(scaled(face_normal, up), scaled(across, over)))
}

/// The seat frame at `at` with Z along `z`: X the axis of `axes` least along `z` (the first of
/// those as little along it), square to it.
fn seat(at: Point3, z: Point3, axes: &Frame3) -> Frame3 {
    let z = unit(z);
    let mut reference = axes.x;
    for axis in [axes.y, axes.z] {
        if dot(axis, z).abs() < dot(reference, z).abs() {
            reference = axis;
        }
    }
    frame(at, unit(minus(reference, scaled(z, dot(reference, z)))), z)
}

/// The frame at `origin` with these X and Z, its Y square to both (right-handed).
fn frame(origin: Point3, x: Point3, z: Point3) -> Frame3 {
    Frame3 { origin, x, y: cross(z, x), z }
}
