//! Edits of the machine profiles: a read of a machine's anchors recorded, a machine adopted.

use super::super::catalog::{definition_for_device, definition_of_machine_model};
use crate::models::composition::Model;
use crate::setup::machine::read_anchors;
use openspindle_machine_contract::anchors::AnchorConfiguration;

use super::*;

/// Why an edit changed nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct ProfileRefusal(pub &'static str);

/// The anchors read from a connected machine: its profile (made once) says when they were read,
/// and they are read into each of `held` of its machine definition (`read_anchors`), the user's own
/// machine models its setups are on. Those models as they are now; None for a machine OpenSpindle
/// has no machine definition for, or a read that is not valid.
pub fn record_device_anchors(
    profiles: &mut Profiles,
    device: &Device<'_>,
    configuration: &AnchorConfiguration,
    held: &[Model],
) -> Result<Option<Vec<Model>>, ProfileRefusal> {
    let Some(kit) = definition_for_device(device.model) else { return Ok(None) };
    if configuration.validate().is_err() {
        return Ok(None);
    }
    let known = profiles.profiles.contains_key(device.id);
    if !known && profiles.profiles.len() >= PROFILE_LIMIT {
        return Err(ProfileRefusal("This computer holds as many machine profiles as it can."));
    }
    let profile = profiles.profiles.get(device.id).cloned().unwrap_or_else(|| default_profile(Some(device)));
    let profile = DeviceProfile { anchors_read_at: Some(configuration.fetched_at), ..profile };
    profiles.profiles.insert(device.id.to_owned(), profile);
    let models = held
        .iter()
        .filter(|model| definition_of_machine_model(model) == Some(kit))
        .map(|model| read_anchors(kit, model, configuration))
        .collect();
    Ok(Some(models))
}

/// A connected device gets its own profile (made from defaults once) and is selected.
pub fn adopt_device(profiles: &mut Profiles, device: &Device<'_>) -> Result<(), ProfileRefusal> {
    if !profiles.profiles.contains_key(device.id) {
        if profiles.profiles.len() >= PROFILE_LIMIT {
            return Err(ProfileRefusal("This computer holds as many machine profiles as it can."));
        }
        profiles.profiles.insert(device.id.to_owned(), default_profile(Some(device)));
    }
    profiles.selected_id = device.id.to_owned();
    Ok(())
}
