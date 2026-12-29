//! Machine profiles: the domain's profiles (`machines::profile`) behind the port
//! (`DomainProfiles`), and storing them in the data folder (`storage/profiles.json`).

use std::sync::Arc;

use openspindle_domain::machines::catalog::{definition_of_machine_model, definition_of_model};
use openspindle_domain::machines::profile::{
    self, Device, DeviceProfile, ProfileRefusal, Profiles, WORKSPACE_PROFILE, profile_definition,
    profile_device_id,
};
use openspindle_domain::models::composition::Model;
use openspindle_domain::setup::machine::{added_anchors, bed_offset, model_anchors};
use openspindle_host::storage::{STORAGE_MAX_BYTES, StorageKey};
use openspindle_ports::host::{
    LoadIssue, Loaded, MachineOutline, ProfileDevice, ProfileEdit, ProfileOutline, ProfilesOutline,
    StoredDoc, UserAnchor,
};
use openspindle_ports::{BoxFuture, Edit, HostError, ProfilesEngine, Refusal};

use super::storage::HostStorage;

/// The stored profiles (`storage/profiles.json`); nothing stored starts new ones. A file that
/// cannot be read is kept as a backup first, said as a load issue, and new profiles start.
pub(super) fn load(storage: &HostStorage) -> BoxFuture<'_, Result<Loaded<Profiles>, HostError>> {
    Box::pin(async move {
        let service = storage.service();
        let io = |error: std::io::Error| HostError::Io {
            path: storage.file(StorageKey::Profiles),
            message: error.to_string(),
        };
        let read = match service.read(StorageKey::Profiles).await.map_err(io)? {
            None => Ok(None),
            Some(text) if text.len() > STORAGE_MAX_BYTES => Err("It is too large to read.".to_owned()),
            Some(text) => {
                serde_json::from_str::<Profiles>(&text).map(Some).map_err(|error| error.to_string())
            }
        };
        match read {
            Ok(stored) => {
                Ok(Loaded { data: stored.unwrap_or_else(profile::create_profiles), issues: Vec::new() })
            }
            Err(problem) => {
                let backup = service.backup(StorageKey::Profiles).await.map_err(io)?;
                let issue = LoadIssue {
                    doc: StoredDoc::DeviceProfiles,
                    message: format!("The machine profiles could not be read: {problem}"),
                    backup: backup.map(|backup| backup.location),
                };
                storage.note(issue.clone());
                Ok(Loaded { data: profile::create_profiles(), issues: vec![issue] })
            }
        }
    })
}

/// Writes the profiles as a whole (`storage/profiles.json`).
pub(super) fn save(storage: &HostStorage, profiles: Profiles) -> BoxFuture<'_, Result<(), HostError>> {
    Box::pin(async move {
        let text = serde_json::to_string(&profiles).map_err(|error| {
            HostError::Format(format!("The machine profiles could not be written: {error}"))
        })?;
        storage.service().write(StorageKey::Profiles, text).await.map_err(|error| HostError::Io {
            path: storage.file(StorageKey::Profiles),
            message: error.to_string(),
        })
    })
}

// ---------------------------------------------------------------------------------------------
// The engine

/// The device profiles' rules over the domain's profiles and machine definitions.
#[derive(Clone, Copy, Debug, Default)]
pub struct DomainProfiles;

fn profile_of<'a>(profiles: &'a Profiles, id: &str) -> Result<&'a DeviceProfile, Refusal> {
    profiles.profiles.get(id).ok_or_else(|| Refusal::new("This machine profile is not on this computer."))
}

fn refused(reason: ProfileRefusal) -> Refusal {
    Refusal::new(reason.0)
}

/// What the Machine page reads of a profile.
fn profile_outline(id: &str, profile: &DeviceProfile) -> ProfileOutline {
    ProfileOutline {
        id: id.to_owned(),
        name: profile.name.clone(),
        device_id: profile_device_id(id).map(str::to_owned),
        read_anchors_at: profile.anchors_read_at.map(|at| at as u64),
    }
}

/// What the Anchors card edits of a machine model of the user's own (not a machine definition's own,
/// but of one); None for any other model.
fn machine_outline(model: &Model) -> Option<MachineOutline> {
    if definition_of_model(&model.id).is_some() {
        return None;
    }
    let kit = definition_of_machine_model(model)?;
    let anchors = model_anchors(kit, model)
        .into_iter()
        .filter(|anchor| kit.anchors.contains(&anchor.id.as_str()))
        .map(|anchor| anchor.name.clone())
        .collect();
    Some(MachineOutline {
        model: model.id.clone(),
        anchors,
        table: kit.table.clone(),
        bed: kit.bed.clone(),
        bed_origin: kit.machine.root.at(&kit.bed).map_or([0.0; 3], |bed| bed.transform.origin),
        bed_offset: bed_offset(kit, model),
        added_anchors: added_anchors(kit, model)
            .into_iter()
            .map(|anchor| UserAnchor {
                id: anchor.id.clone(),
                name: anchor.name.clone(),
                offset: [anchor.position[0], anchor.position[1]],
            })
            .collect(),
    })
}

impl DomainProfiles {
    fn applied(&self, profiles: &Profiles, edit: &ProfileEdit) -> Result<Profiles, Refusal> {
        let mut next = profiles.clone();
        match edit {
            ProfileEdit::AdoptDevice { id, name, model: device_model } => {
                profile::adopt_device(&mut next, &Device { id, name, model: device_model })
                    .map_err(refused)?;
            }
            _ => return Err(Refusal::new("Not available yet.")),
        }
        Ok(next)
    }
}

impl ProfilesEngine for DomainProfiles {
    fn loaded(&self, stored: Option<Profiles>) -> Profiles {
        stored.unwrap_or_else(profile::create_profiles)
    }

    fn outline(&self, profiles: &Profiles, models: &[Model]) -> Result<Arc<ProfilesOutline>, Refusal> {
        let outlines = profiles.profiles.iter().map(|(id, profile)| profile_outline(id, profile)).collect();
        Ok(Arc::new(ProfilesOutline {
            profiles: outlines,
            workspace_profile: WORKSPACE_PROFILE.to_owned(),
            machines: models.iter().filter_map(machine_outline).collect(),
        }))
    }

    fn apply(&self, profiles: &Profiles, edit: &ProfileEdit) -> Result<Profiles, Refusal> {
        self.applied(profiles, edit)
    }

    fn record_anchors(
        &self,
        profiles: &Profiles,
        device: &ProfileDevice,
        configuration: &openspindle_ports::AnchorConfiguration,
        held: &[Model],
    ) -> Result<Option<(Profiles, Vec<Model>)>, Refusal> {
        let mut next = profiles.clone();
        let named = Device { id: &device.id, name: &device.name, model: &device.model };
        let models =
            profile::record_device_anchors(&mut next, &named, configuration, held).map_err(refused)?;
        Ok(models.map(|models| (next, models)))
    }

    fn use_profile(&self, profiles: &Profiles, profile: &str) -> Result<Edit, Refusal> {
        profile_of(profiles, profile)?;
        profile_definition(profile).ok_or_else(|| Refusal::new("OpenSpindle doesn't know this machine."))?;
        Ok(Edit::SetupsMachine { device: profile_device_id(profile).map(str::to_owned) })
    }
}
