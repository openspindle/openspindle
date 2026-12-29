//! The positions a machine stores and names.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::primitives::{has_control_character, is_coordinate, validate_display_name};
use crate::{Invalid, check};

/// A position the machine stores and names, such as a corner stock is set against, in machine
/// XY millimetres. Its id stays the same across reads: setups keep positions relative to it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MachineAnchor {
    pub id: String,
    pub name: String,
    pub x: f64,
    pub y: f64,
}

impl MachineAnchor {
    pub fn validate(&self) -> Result<(), Invalid> {
        check(
            !self.id.is_empty() && self.id.chars().count() <= 200 && !has_control_character(&self.id),
            "Remove control characters.",
        )?;
        validate_display_name(&self.name)?;
        check(is_coordinate(self.x) && is_coordinate(self.y), "Anchors are within ±10,000 mm.")
    }
}

fn unique<'a>(ids: impl Iterator<Item = &'a str>) -> bool {
    let mut seen = HashSet::new();
    ids.into_iter().all(|id| seen.insert(id))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AnchorSource {
    FirmwareConfig,
}

/// The anchors read from the machine's configuration: positions, not a work offset.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnchorConfiguration {
    pub source: AnchorSource,
    pub anchors: Vec<MachineAnchor>,
    pub fetched_at: f64,
}

impl AnchorConfiguration {
    pub fn validate(&self) -> Result<(), Invalid> {
        check((1..=32).contains(&self.anchors.len()), "A machine stores 1 to 32 anchors.")?;
        for anchor in &self.anchors {
            anchor.validate()?;
        }
        check(unique(self.anchors.iter().map(|anchor| anchor.id.as_str())), "Each anchor needs its own id.")?;
        check(self.fetched_at >= 0.0, "Expected when the anchors were read.")
    }
}

/// A position of one of the machine's own anchors, by id, in machine XY millimetres.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnchorPosition {
    pub id: String,
    pub x: f64,
    pub y: f64,
}

/// What the machine is to store: its own anchors, each by id in machine XY millimetres.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WriteAnchorsRequest {
    pub anchors: Vec<AnchorPosition>,
}

impl WriteAnchorsRequest {
    pub fn validate(&self) -> Result<(), Invalid> {
        check((1..=32).contains(&self.anchors.len()), "Name 1 to 32 anchors.")?;
        for anchor in &self.anchors {
            check(
                !anchor.id.is_empty()
                    && anchor.id.chars().count() <= 200
                    && !has_control_character(&anchor.id),
                "Remove control characters.",
            )?;
            check(is_coordinate(anchor.x) && is_coordinate(anchor.y), "Anchors are within ±10,000 mm.")?;
        }
        check(unique(self.anchors.iter().map(|anchor| anchor.id.as_str())), "Each anchor needs its own id.")
    }
}

/// The anchors a write stored, as the machine reads them back, and whether its own moves use
/// them only once it restarts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WriteAnchorsResult {
    pub anchors: AnchorConfiguration,
    pub after_restart: bool,
}
