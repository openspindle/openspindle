//! How a node moves in its parent (`Joint`, on the model), and where an occurrence of the model has it
//! (`JointState`): a vise's jaw slides, a fourth axis turns. Any node of any model may have one.

use openspindle_machine_contract::Invalid;
use serde::{Deserialize, Serialize};

use super::point::{GeometryRef, OwnRef};
use crate::geometry::rotation::{Frame3, sin_cos_degrees};
use crate::primitives::{Point3, check};

/// How a node moves relative to its parent, about where it is mounted: not at all, along an
/// axis (mm), or about an axis through its frame's origin (degrees). The axis is a unit vector
/// in the node's own axes; at 0 the node is where its model has it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum JointMotion {
    #[default]
    Rigid,
    Slider {
        axis: Point3,
        min: f64,
        max: f64,
    },
    Revolute {
        axis: Point3,
        min: f64,
        max: f64,
    },
}

impl JointMotion {
    pub fn is_rigid(&self) -> bool {
        matches!(self, Self::Rigid)
    }

    /// How far it goes: mm for a slide, degrees for a turn; None when it does not move.
    pub fn limits(&self) -> Option<(f64, f64)> {
        match self {
            Self::Rigid => None,
            Self::Slider { min, max, .. } | Self::Revolute { min, max, .. } => Some((*min, *max)),
        }
    }

    /// Where it moves the node at `value`, in the frame it is mounted in.
    pub fn frame(&self, value: f64) -> Frame3 {
        match self {
            Self::Rigid => Frame3::IDENTITY,
            Self::Slider { axis, .. } => Frame3::at(axis.map(|component| component * value)),
            Self::Revolute { axis, .. } => turn_about(*axis, value),
        }
    }

    pub fn validate(&self) -> Result<(), Invalid> {
        let (Self::Slider { axis, min, max } | Self::Revolute { axis, min, max }) = self else {
            return Ok(());
        };
        let length = axis.iter().map(|value| value * value).sum::<f64>().sqrt();
        check(
            axis.iter().all(|value| value.is_finite()) && (length - 1.0).abs() < 1e-6,
            "A joint's axis is a unit vector.",
        )?;
        check(min.is_finite() && max.is_finite() && min <= max, "A joint's limits are a range.")
    }
}

/// A turn of `degrees` about the unit `axis` through the origin (right-handed).
fn turn_about(axis: Point3, degrees: f64) -> Frame3 {
    let (sin, cos) = sin_cos_degrees(degrees);
    let [ux, uy, uz] = axis;
    let column = |v: Point3| {
        let along = ux * v[0] + uy * v[1] + uz * v[2];
        let cross = [uy * v[2] - uz * v[1], uz * v[0] - ux * v[2], ux * v[1] - uy * v[0]];
        [0, 1, 2].map(|i| v[i] * cos + cross[i] * sin + axis[i] * along * (1.0 - cos))
    };
    Frame3 {
        origin: [0.0; 3],
        x: column([1.0, 0.0, 0.0]),
        y: column([0.0, 1.0, 0.0]),
        z: column([0.0, 0.0, 1.0]),
    }
}

/// Where an occurrence has a jointed node of its model: at a value (mm or degrees), or where its point
/// `own` (of the node or a node below it) touches the face at `other` (a jaw closed on the
/// stock). A touch slides the node along its axis until `own` is in the plane through `other`
/// square to `other`'s direction, or to the joint's axis where `other` has none.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum JointState {
    Value { value: f64 },
    Contact { own: OwnRef, other: GeometryRef },
}

impl JointState {
    pub fn validate(&self) -> Result<(), Invalid> {
        match self {
            Self::Value { value } => check(value.is_finite(), "A joint's value is a number."),
            Self::Contact { own, other } => {
                own.validate()?;
                other.validate()
            }
        }
    }
}
