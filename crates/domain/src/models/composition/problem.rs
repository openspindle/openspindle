//! What the resolver could not do, as values: a missing model, occurrence, node or point, a cycle, mates
//! it does not solve or that disagree, a joint beyond its limits. Nothing it cannot place is put
//! at 0.

use std::fmt;

use super::path::{NodeId, NodeRef};
use super::point::GeometryRef;
use super::relation::ConstraintKind;
use crate::geometry::rotation::Misfit;
use openspindle_nc::numbers::{fixed, parse_number};

#[derive(Debug, Clone, PartialEq)]
pub enum Problem {
    /// An occurrence is of a model the source has not.
    MissingModel { use_id: NodeId, model: String },
    /// An occurrence's relation or joint state names an occurrence the setup has not.
    MissingUse { use_id: NodeId, other: NodeId },
    /// A node its model has not.
    MissingNode { node: NodeRef },
    /// A face, an edge, a vertex or a named point its node has not.
    MissingPoint { point: GeometryRef },
    /// A face, an edge or a vertex of a node that has no body: it draws nothing and has
    /// nothing below it.
    NoBox { node: NodeRef },
    /// An occurrence other than the machine without a relation.
    NoRelation { use_id: NodeId },
    /// Uses that each need where the next one is, the last the first.
    Cycle { uses: Vec<NodeId> },
    /// An occurrence needs one that could not be placed.
    Needs { use_id: NodeId, other: NodeId },
    /// A mate's point (by its index in the relation) has no direction it needs.
    NoAxis { use_id: NodeId, mate: usize },
    /// A combination of mates the resolver does not solve.
    Unsupported { use_id: NodeId, mates: Vec<ConstraintKind> },
    /// A relation's `dof_offset` moves the occurrence along what its mates hold.
    Free { use_id: NodeId },
    /// A mate is apart by this much, mm, where the others put the occurrence.
    Apart { use_id: NodeId, mate: usize, by: f64 },
    /// A mate's directions disagree with the others' (a pin not square to the face it rests on,
    /// faces at another angle than their counterparts).
    Askew { use_id: NodeId, mate: usize },
    /// A mate's face is parallel to one it must cross (two faces that leave a slide free).
    Parallel { use_id: NodeId, mate: usize },
    /// Two pins do not fit their two holes.
    Seat { use_id: NodeId, misfit: Misfit },
    /// A joint state or a pose for a node that has no joint, or for the root.
    NotAJoint { node: NodeRef },
    /// A touch on a joint that turns.
    TouchTurns { node: NodeRef },
    /// A touch whose own point the joint does not move.
    TouchUnmoved { node: NodeRef },
    /// A touch whose face is parallel to the joint's slide.
    TouchParallel { node: NodeRef },
    /// A joint beyond its limits.
    JointLimit { node: NodeRef, value: f64, min: f64, max: f64 },
    /// A node the resolver did not place (`problems` says why).
    Unresolved { node: NodeRef },
    /// The setup names no work origin.
    NoWorkOrigin,
    /// The setup names no stock.
    NoStock,
}

fn number(value: f64) -> String {
    parse_number(&fixed(value, 3)).to_string()
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingModel { use_id, model } => write!(f, "{use_id}: there is no model \"{model}\"."),
            Self::MissingUse { use_id, other } => {
                write!(f, "{use_id}: there is no \"{other}\" in the setup.")
            }
            Self::MissingNode { node } => write!(f, "There is no part {node}."),
            Self::MissingPoint { point } => write!(f, "There is no point {point}."),
            Self::NoBox { node } => write!(f, "{node} has no box."),
            Self::NoRelation { use_id } => write!(f, "{use_id} is not placed."),
            Self::Cycle { uses } => {
                let names: Vec<&str> = uses.iter().map(NodeId::as_str).collect();
                write!(f, "{} are each placed on the next.", names.join(", "))
            }
            Self::Needs { use_id, other } => write!(f, "{use_id} is placed on {other}, which is not placed."),
            Self::NoAxis { use_id, mate } => {
                write!(f, "{use_id}: mate {} needs a point with a direction.", mate + 1)
            }
            Self::Unsupported { use_id, mates } if mates.is_empty() => {
                write!(f, "{use_id} has no mates to place it.")
            }
            Self::Unsupported { use_id, mates } => {
                let kinds: Vec<&str> = mates.iter().map(|kind| kind.label()).collect();
                write!(f, "{use_id}: mates {} do not place it.", kinds.join(", "))
            }
            Self::Free { use_id } => write!(f, "{use_id}: its offset moves it along what its mates hold."),
            Self::Apart { use_id, mate, by } => {
                write!(f, "{use_id}: mate {} is {} mm apart.", mate + 1, number(*by))
            }
            Self::Askew { use_id, mate } => write!(f, "{use_id}: mate {} is at another angle.", mate + 1),
            Self::Parallel { use_id, mate } => {
                write!(f, "{use_id}: mate {} is parallel to another.", mate + 1)
            }
            Self::Seat { use_id, misfit } => write!(f, "{use_id}: {}.", misfit.text("its pins")),
            Self::NotAJoint { node } => write!(f, "{node} does not move."),
            Self::TouchTurns { node } => write!(f, "{node} turns, so it cannot be closed on a face."),
            Self::TouchUnmoved { node } => write!(f, "{node} does not move the point it closes on a face."),
            Self::TouchParallel { node } => write!(f, "{node} slides along the face it closes on."),
            Self::JointLimit { node, value, min, max } => {
                write!(f, "{node} is at {}, beyond {} to {}.", number(*value), number(*min), number(*max))
            }
            Self::Unresolved { node } => write!(f, "{node} is not placed."),
            Self::NoWorkOrigin => f.write_str("The setup has no work origin."),
            Self::NoStock => f.write_str("The setup has no stock."),
        }
    }
}
