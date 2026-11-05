//! An occurrence of a model in a setup: the machine, a board, a vise, the stock, the part, the work
//! origin. Each is a model (or a plain box, or nothing but an Origin), with its relation to the
//! other members, where it has its model's joints and parts, points of its own
//! (anchors read from the machine, captured coordinates, probed corners) and flags.

use std::collections::BTreeMap;

use openspindle_machine_contract::Invalid;
use serde::{Deserialize, Serialize};

use super::category::Category;
use super::frame_file::{self, validate_frame};
use super::joint::JointState;
use super::model::ModelSource;
use super::path::{NodeId, NodePath, NodeRef};
use super::point::Point;
use super::relation::Relation;
use crate::geometry::rotation::Frame3;
use crate::primitives::{Point3, check, validate_entity_id, validate_point3, validate_text};

/// How sure the composition is of where something is: fixed to what it is on, found by a probe
/// or read from the machine or confirmed by the user (`at`, ms since the epoch), or only as
/// good as how it was put there (a stock laid by hand).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum PositionBasis {
    #[default]
    Nominal,
    Measured {
        measured_at: f64,
    },
    Estimated,
}

impl PositionBasis {
    pub fn is_known(&self) -> bool {
        *self == PositionBasis::Nominal
    }

    /// How sure: Uncertain below Measured below Known.
    fn rank(&self) -> u8 {
        match self {
            PositionBasis::Estimated => 0,
            PositionBasis::Measured { .. } => 1,
            PositionBasis::Nominal => 2,
        }
    }

    /// The less certain of two; of two measured, the earlier.
    pub fn least(self, other: PositionBasis) -> PositionBasis {
        match (self, other) {
            (PositionBasis::Measured { measured_at: a }, PositionBasis::Measured { measured_at: b }) => {
                PositionBasis::Measured { measured_at: a.min(b) }
            }
            _ if other.rank() < self.rank() => other,
            _ => self,
        }
    }
}

/// What an occurrence is an occurrence of.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum OccurrenceSource {
    /// A model the setup's `ModelSource` gives, by id.
    Model { id: String },
    /// A plain box of this width, depth and height (`Node::box_of`).
    FixedBox { size: Point3 },
    /// A plain box the size of the node `of`'s box (in that node's frame, as its occurrence has it) with
    /// `low` more below it and `high` more above it along each axis: a stock sized from the part
    /// it is cut to.
    RelativeBox { of: NodeRef, low: Point3, high: Point3 },
    /// Nothing drawn: a frame with its Origin alone (the work origin).
    CoordinateSystem,
}

/// A point an occurrence adds to a node of its model, or puts in place of the model's point of the
/// same id there (an anchor as read from the machine, a measured tool setter top), and how
/// sure it is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OccurrencePoint {
    #[serde(default, skip_serializing_if = "NodePath::is_root")]
    pub node: NodePath,
    pub point: Point,
    #[serde(default)]
    pub position_basis: PositionBasis,
}

fn is_no(value: &bool) -> bool {
    !*value
}

/// A member of a setup.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Occurrence {
    /// Unique among the setup's occurrences, and never changes: references name it by this.
    pub id: NodeId,
    pub name: String,
    pub model: OccurrenceSource,
    /// Where it is; None for the setup's root, the machine, whose frame is the machine's
    /// coordinates (MCS).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relation: Option<Relation>,
    /// How sure its relation is of where it puts it (a stock laid by hand is Uncertain).
    #[serde(default)]
    pub position_basis: PositionBasis,
    /// Grounded: edits and imports leave its relation alone.
    #[serde(default, skip_serializing_if = "is_no")]
    pub grounded: bool,
    /// Where it has its model's jointed nodes, by path; one it gives none of is at 0.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub joints: BTreeMap<NodePath, JointState>,
    /// Where it has nodes of its model in their parents, by path, in place of their mounts (a
    /// part moved in this setup in Fusion).
    #[serde(default, with = "frame_file::by_path", skip_serializing_if = "BTreeMap::is_empty")]
    pub transform_overrides: BTreeMap<NodePath, Frame3>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub points: Vec<OccurrencePoint>,
    /// Whether it is on the machine; one that is off draws and collides nothing.
    #[serde(default, skip_serializing_if = "is_no")]
    pub suppressed: bool,
    /// Whether the tool may cut it (the stock, a sacrificial board); the rest collide.
    #[serde(default, skip_serializing_if = "is_no")]
    pub machinable: bool,
    /// Where its program's setup put it, as the import or the last update from the program set it
    /// up; None for an occurrence the program did not place.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub imported: Option<Relation>,
}

impl Occurrence {
    /// An occurrence of `model` where `relation` puts it, with nothing more said.
    pub fn new(id: &str, name: &str, model: OccurrenceSource, relation: Option<Relation>) -> Self {
        Self {
            id: NodeId::new(id),
            name: name.to_owned(),
            model,
            relation,
            position_basis: PositionBasis::Nominal,
            grounded: false,
            joints: BTreeMap::new(),
            transform_overrides: BTreeMap::new(),
            points: Vec::new(),
            suppressed: false,
            machinable: false,
            imported: None,
        }
    }

    /// Whether it is an occurrence of a model tagged `category`, as `models` has the model.
    pub fn is_of(&self, category: Category, models: &dyn ModelSource) -> bool {
        match &self.model {
            OccurrenceSource::Model { id } => {
                models.model(id).is_some_and(|model| model.categories.contains(&category))
            }
            OccurrenceSource::FixedBox { .. }
            | OccurrenceSource::RelativeBox { .. }
            | OccurrenceSource::CoordinateSystem => false,
        }
    }

    /// Its own point `id` on the node `node`.
    pub fn point(&self, node: &NodePath, id: &str) -> Option<&OccurrencePoint> {
        self.points.iter().find(|point| point.node == *node && point.point.id == id)
    }

    /// It holds together.
    pub fn validate_own(&self) -> Result<(), Invalid> {
        self.id.validate()?;
        validate_text(&self.name)?;
        match &self.model {
            OccurrenceSource::Model { id } => validate_entity_id(id)?,
            OccurrenceSource::FixedBox { size } => {
                validate_point3(size)?;
                check(size.iter().all(|value| *value >= 0.0), "A box's size is 0 or more.")?;
            }
            OccurrenceSource::RelativeBox { of, low, high } => {
                of.validate()?;
                validate_point3(low)?;
                validate_point3(high)?;
            }
            OccurrenceSource::CoordinateSystem => {}
        }
        if let Some(relation) = &self.relation {
            relation.validate()?;
        }
        for (path, state) in &self.joints {
            path.validate()?;
            state.validate()?;
        }
        for (path, pose) in &self.transform_overrides {
            path.validate()?;
            validate_frame(pose)?;
        }
        for (index, point) in self.points.iter().enumerate() {
            point.node.validate()?;
            point.point.validate()?;
            check(
                !self.points[..index]
                    .iter()
                    .any(|other| other.node == point.node && other.point.id == point.point.id),
                "Two points have the same id.",
            )?;
        }
        Ok(())
    }
}
