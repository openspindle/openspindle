//! Assembly relations: how an occurrence sits relative to the other members of its setup. It is placed
//! by one of its points at another's point, or mated to other members' points and faces (a pin
//! in a hole, an underside resting on a top, a side against a jaw). Every relation is between
//! any models; none is per kind.

use std::fmt;

use openspindle_machine_contract::Invalid;
use serde::{Deserialize, Serialize};

use super::frame_file::{self, is_identity, validate_frame};
use super::path::NodeId;
use super::point::{GeometryRef, OwnRef};
use crate::geometry::rotation::Frame3;

/// Where an occurrence is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Relation {
    /// Its point `by` at the point `on`, turned and moved by `offset` in `on`'s node's axes: the
    /// occurrence's frame is `on ∘ offset ∘ by⁻¹`, each point a frame with its node's axes.
    Joint {
        to: GeometryRef,
        #[serde(default)]
        origin: OwnRef,
        #[serde(default, with = "frame_file", skip_serializing_if = "is_identity")]
        offset: Frame3,
    },
    /// Where its mates put it; `dof_offset` places it along what they leave free, in the frame of the
    /// first face it rests on (see `resolve`).
    Constrained {
        constraints: Vec<Constraint>,
        #[serde(default, with = "frame_file", skip_serializing_if = "is_identity")]
        dof_offset: Frame3,
    },
}

impl Relation {
    /// The points of other members it names.
    /// The one occurrence it names: what it is placed on, or the occurrence all its mates are with; None where
    /// its mates are with several.
    pub fn one_occurrence(&self) -> Option<&NodeId> {
        let references = self.references();
        let first = &references.first()?.occurrence;
        references.iter().all(|reference| reference.occurrence == *first).then_some(first)
    }

    pub fn references(&self) -> Vec<&GeometryRef> {
        match self {
            Self::Joint { to: on, .. } => vec![on],
            Self::Constrained { constraints: mates, .. } => mates.iter().map(Constraint::other).collect(),
        }
    }

    pub fn validate(&self) -> Result<(), Invalid> {
        match self {
            Self::Joint { to: on, origin: by, offset } => {
                on.validate()?;
                by.validate()?;
                validate_frame(offset)
            }
            Self::Constrained { constraints: mates, dof_offset: free } => {
                for mate in mates {
                    mate.own().validate()?;
                    mate.other().validate()?;
                }
                validate_frame(free)
            }
        }
    }
}

/// One constraint between a point of the occurrence's own model and a point of another member.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Constraint {
    /// The two points are the same.
    Coincident { own: OwnRef, other: GeometryRef },
    /// The two points' axes are the same line: a pin in a hole.
    Concentric { own: OwnRef, other: GeometryRef },
    /// Its face in the other's plane, normals opposed: on the primary datum an underside on a
    /// top, on a secondary one a side against a side (a stock's side against a jaw).
    Coplanar { own: OwnRef, other: GeometryRef, datum: Datum },
}

/// Which datum a coplanar constraint locates on, as 3-2-1 location orders them: the primary
/// plane an occurrence rests on, or a secondary one it is set against.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Datum {
    Primary,
    Secondary,
}

/// What a mate is, without its points.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ConstraintKind {
    Coincident,
    Concentric,
    Coplanar(Datum),
}

impl ConstraintKind {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Coincident => "coincident",
            Self::Concentric => "concentric",
            Self::Coplanar(_) => "coplanar",
        }
    }
}

impl fmt::Display for ConstraintKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

impl Constraint {
    /// A mate of `kind` between `own` and `other`.
    pub fn of(kind: ConstraintKind, own: OwnRef, other: GeometryRef) -> Self {
        match kind {
            ConstraintKind::Coincident => Self::Coincident { own, other },
            ConstraintKind::Concentric => Self::Concentric { own, other },
            ConstraintKind::Coplanar(datum) => Self::Coplanar { own, other, datum },
        }
    }

    pub fn kind(&self) -> ConstraintKind {
        match self {
            Self::Coincident { .. } => ConstraintKind::Coincident,
            Self::Concentric { .. } => ConstraintKind::Concentric,
            Self::Coplanar { datum, .. } => ConstraintKind::Coplanar(*datum),
        }
    }

    /// Its point of the occurrence's own model.
    pub fn own(&self) -> &OwnRef {
        match self {
            Self::Coincident { own, .. } | Self::Concentric { own, .. } | Self::Coplanar { own, .. } => own,
        }
    }

    /// Its point of the other member.
    pub fn other(&self) -> &GeometryRef {
        match self {
            Self::Coincident { other, .. }
            | Self::Concentric { other, .. }
            | Self::Coplanar { other, .. } => other,
        }
    }
}
