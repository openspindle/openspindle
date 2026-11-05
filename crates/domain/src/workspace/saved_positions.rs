//! Machine positions the project keeps under a name: a corner a probing found, or one the user
//! stored, to go back to later.

use std::sync::Arc;

use openspindle_machine_contract::Invalid;
use serde::{Deserialize, Serialize};

use crate::models::composition::{NodePath, OccurrencePoint, Point, PositionBasis};
use crate::primitives::{check, validate_entity_id, validate_point3, validate_text};
use openspindle_nc::numbers::trim_space;

/// The most saved positions a project keeps.
pub const SAVED_POSITION_LIMIT: usize = 200;

/// A machine position the project keeps under a name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SavedPosition {
    pub id: String,
    pub name: String,
    /// Machine X, Y and Z, mm.
    pub machine: [f64; 3],
    /// The device whose machine coordinates these are; None where it was not known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    pub source: PositionSource,
    /// When it was stored, in ms since the epoch.
    pub created_at: f64,
}

/// Where a saved position came from: what probing on a setup found, an operation's or a strategy's
/// run, or the user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum PositionSource {
    Probed { setup: String, operation: Option<String> },
    Manual,
}

impl SavedPosition {
    pub fn validate(&self) -> Result<(), Invalid> {
        validate_entity_id(&self.id)?;
        validate_text(&self.name)?;
        validate_point3(&self.machine)?;
        if let Some(device) = &self.device {
            validate_entity_id(device)?;
        }
        if let PositionSource::Probed { setup: plate, operation } = &self.source {
            validate_entity_id(plate)?;
            if let Some(operation) = operation {
                validate_entity_id(operation)?;
            }
        }
        check(self.created_at.is_finite() && self.created_at >= 0.0, "Expected when it was stored.")
    }
}

impl SavedPosition {
    /// The saved position as a point of a machine occurrence, in the machine's own coordinates (the root of
    /// its model), measured when it was saved.
    pub fn point(&self) -> OccurrencePoint {
        OccurrencePoint {
            node: NodePath::root(),
            point: Point::new(&self.id, &self.name, self.machine),
            position_basis: PositionBasis::Measured { measured_at: self.created_at },
        }
    }
}

/// The project's saved positions with `coordinate` added after them, its name trimmed: refused for
/// an id the project already holds, a saved position that is not valid (`SavedPosition::validate`)
/// or a project at the limit.
pub fn add_saved_position(
    coordinates: &[Arc<SavedPosition>],
    coordinate: &SavedPosition,
) -> Result<Vec<Arc<SavedPosition>>, String> {
    let added = SavedPosition { name: trim_space(&coordinate.name).to_owned(), ..coordinate.clone() };
    // Probing the same thing again replaces what it found.
    let probed = matches!(added.source, PositionSource::Probed { .. });
    let replaced = |item: &SavedPosition| probed && item.source == added.source && item.name == added.name;
    let kept: Vec<_> = coordinates.iter().filter(|item| !replaced(item)).cloned().collect();
    if kept.len() >= SAVED_POSITION_LIMIT {
        return Err(format!("A project holds at most {SAVED_POSITION_LIMIT} coordinates."));
    }
    if kept.iter().any(|item| item.id == coordinate.id) {
        return Err("The project already holds this saved position.".to_owned());
    }
    coordinate.validate().map_err(|invalid| invalid.0)?;
    Ok(kept.into_iter().chain([Arc::new(added)]).collect())
}

/// The project's saved positions with one renamed, its name trimmed; None where it already has that
/// name. Refused for an id the project does not hold, or a name that is not one (`validate_text`).
pub fn rename_saved_position(
    coordinates: &[Arc<SavedPosition>],
    id: &str,
    name: &str,
) -> Result<Option<Vec<Arc<SavedPosition>>>, String> {
    let Some(at) = coordinates.iter().position(|item| item.id == id) else {
        return Err("The saved position no longer exists.".to_owned());
    };
    validate_text(name).map_err(|invalid| invalid.0)?;
    let name = trim_space(name);
    if coordinates[at].name == name {
        return Ok(None);
    }
    let mut next = coordinates.to_vec();
    next[at] = Arc::new(SavedPosition { name: name.to_owned(), ..(*coordinates[at]).clone() });
    Ok(Some(next))
}

/// The project's saved positions without one; refused for an id the project does not hold.
pub fn remove_saved_position(
    coordinates: &[Arc<SavedPosition>],
    id: &str,
) -> Result<Vec<Arc<SavedPosition>>, String> {
    if !coordinates.iter().any(|item| item.id == id) {
        return Err("The saved position no longer exists.".to_owned());
    }
    Ok(coordinates.iter().filter(|item| item.id != id).cloned().collect())
}
