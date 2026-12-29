//! Machine profiles: what OpenSpindle keeps of a machine (a device) on this computer: its name and
//! when its anchors were last read (`record_device_anchors`). The profiles are kept on the computer
//! (`DeviceProfiles`), with the one selected.

use std::ops::{Deref, DerefMut};

use indexmap::IndexMap;
use openspindle_machine_contract::Invalid;
use serde::{Deserialize, Serialize};

use super::catalog::{STARTER, definition_for_device_id};
use super::definition::MachineDefinition;
use crate::primitives::{check, validate_entity_id, validate_text};

mod edits;
pub use edits::*;

/// The profile used when no machine is selected.
pub const WORKSPACE_PROFILE: &str = "workspace";

/// The device a profile id stands for; the workspace profile has none.
pub fn profile_device_id(id: &str) -> Option<&str> {
    (id != WORKSPACE_PROFILE).then_some(id)
}

/// The most profiles a computer keeps.
pub const PROFILE_LIMIT: usize = 100;

/// What OpenSpindle keeps of a machine on this computer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DeviceProfile {
    #[serde(deserialize_with = "crate::primitives::trimmed")]
    pub name: String,
    /// When its anchors were last read, ms since the epoch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchors_read_at: Option<f64>,
}

impl DeviceProfile {
    pub fn validate(&self) -> Result<(), Invalid> {
        validate_text(&self.name)?;
        if let Some(at) = self.anchors_read_at {
            check(at >= 0.0, "Expected when the anchors were read.")?;
        }
        Ok(())
    }
}

/// Profiles by id, a device's (`ConnectedDevice::machine_id`) or the workspace's. In the order they
/// were added, as a JavaScript object keeps ids that are not array indexes, which device ids and
/// the workspace's are not.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct DeviceProfiles(pub IndexMap<String, DeviceProfile>);

impl DeviceProfiles {
    pub fn validate(&self) -> Result<(), Invalid> {
        for (id, profile) in &self.0 {
            validate_entity_id(id)?;
            profile.validate()?;
        }
        check(
            self.0.len() <= PROFILE_LIMIT,
            &format!("A computer holds at most {PROFILE_LIMIT} machine profiles."),
        )
    }
}

impl Deref for DeviceProfiles {
    type Target = IndexMap<String, DeviceProfile>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for DeviceProfiles {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl FromIterator<(String, DeviceProfile)> for DeviceProfiles {
    fn from_iter<I: IntoIterator<Item = (String, DeviceProfile)>>(iter: I) -> Self {
        Self(iter.into_iter().collect())
    }
}

/// The profiles a computer keeps, and the one selected.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Profiles {
    pub selected_id: String,
    pub profiles: DeviceProfiles,
}

impl Profiles {
    pub fn validate(&self) -> Result<(), Invalid> {
        validate_entity_id(&self.selected_id)?;
        self.profiles.validate()
    }
}

/// A device as a profile names it.
pub struct Device<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub model: &'a str,
}

/// The machine definition of a profile's machine: its device's, the machine a new project is set up on for the
/// workspace profile (`STARTER`); None for a device of a machine OpenSpindle has no machine definition for.
pub fn profile_definition(id: &str) -> Option<&'static MachineDefinition> {
    match profile_device_id(id) {
        Some(device) => definition_for_device_id(device),
        None => Some(*STARTER),
    }
}

/// A machine's first profile, or the workspace's without one: its name, its anchors not read yet.
pub fn default_profile(device: Option<&Device<'_>>) -> DeviceProfile {
    DeviceProfile {
        name: device.map_or("Workspace Defaults", |device| device.name).to_owned(),
        anchors_read_at: None,
    }
}

/// The profiles a computer starts with: the workspace's.
pub fn create_profiles() -> Profiles {
    Profiles {
        selected_id: WORKSPACE_PROFILE.to_owned(),
        profiles: [(WORKSPACE_PROFILE.to_owned(), default_profile(None))].into_iter().collect(),
    }
}
