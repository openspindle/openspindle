//! The machine profiles: read once at start, written after each change, edited through the
//! profiles engine. Their edits are no undo steps; the workspace edits they lead to (the project's
//! machine) are. A read of a machine's anchors is read into the machine models of the user's own
//! its setups are on, kept in My Models; a machine definition's own model stays as it is. Models of
//! the Models library are added to setups as occurrences of them, and a setup is set up on a
//! machine model of it.

use openspindle_ports::composition::Model;
use openspindle_ports::composition::{
    Entity, GeometryRef, NO_DEFINITION, OccurrenceEdit, OwnRef, Relation, occurrence_of,
};
use openspindle_ports::host::{Loaded, ProfileDevice, ProfileEdit};
use openspindle_ports::{AnchorConfiguration, ConnectedDevice, HostError, LibraryReason, Profiles, Refusal};

use crate::availability::anchors::device_machine_models;

// The core's own types and imports (`Core`, `Event`, the ports and the state).
use super::*;

/// What a profile edit says while the profiles are still being read.
const LOADING: LibraryReason = LibraryReason::ProfilesLoading;

impl Core {
    pub(super) fn load_profiles(&mut self) {
        let storage = self.services.storage.clone();
        let inbox = self.inbox.clone();
        self.spawn(async move {
            let result = storage.load_profiles().await;
            inbox.post(Event::Done(Box::new(move |core: &mut Core| core.profiles_loaded(result)))).await;
        });
    }

    fn profiles_loaded(&mut self, result: Result<Loaded<Profiles>, HostError>) {
        let stored = match result {
            Ok(loaded) => {
                self.state.libraries.issues.extend(loaded.issues);
                Some(loaded.data)
            }
            // Nothing stored where nothing can be: the profiles start afresh.
            Err(HostError::NotAvailable(reason)) => {
                log::info!("no stored machine profiles: {reason}");
                None
            }
            Err(error) => {
                self.notice(
                    NoticeLevel::Warning,
                    LibraryReason::ProfilesUnreadFor { error: error.to_string() },
                );
                None
            }
        };
        let profiles = self.services.profiles.loaded(stored);
        self.set_profiles(profiles);
        self.profiles_follow_connection();
    }

    /// Keeps `profiles` and their outline; an outline the engine cannot make is a notice.
    fn set_profiles(&mut self, profiles: Profiles) {
        self.state.libraries.profiles = Some(profiles);
        self.profile_outline_follows_library();
    }

    /// The profiles' outline made again, their machine models as the Models library has them now.
    pub(super) fn profile_outline_follows_library(&mut self) {
        let Some(profiles) = self.state.libraries.profiles.clone() else { return };
        match self.services.profiles.outline(&profiles, &self.library_models()) {
            Ok(outline) => self.state.libraries.profile_outline = Some(outline),
            Err(refusal) => self.notice_with(NoticeLevel::Error, LibraryReason::ProfilesUnread, |notice| {
                notice.description = Some(refusal.reason)
            }),
        }
    }

    /// A read of the connected machine's anchors (`configuration`) kept in its profile and read
    /// into the machine models of the user's own its setups are on (`device_machine_models`), kept
    /// in My Models where they changed (`ProfilesEngine::record_anchors`). A machine definition's own
    /// model, which comes with the app, stays as it is. Whether the read was kept: not while the
    /// profiles load, for a machine OpenSpindle has no machine definition for, or a read that is
    /// not valid.
    pub(super) fn record_read(
        &mut self,
        device: &ConnectedDevice,
        configuration: &AnchorConfiguration,
    ) -> bool {
        let Some(profiles) = self.state.libraries.profiles.clone() else { return false };
        let id = device.machine_id();
        let list = self.state.model_library.list.as_deref().unwrap_or_default();
        let held: Vec<Model> = device_machine_models(&self.state.workspace.outline, &id)
            .into_iter()
            .filter_map(|model| list.iter().find(|listed| listed.model.id == model && !listed.bundled))
            .map(|listed| listed.model.clone())
            .collect();
        let named_device = ProfileDevice { id, name: device.name.clone(), model: device.model.clone() };
        let recorded = self.services.profiles.record_anchors(&profiles, &named_device, configuration, &held);
        let (next, models) = match recorded {
            Ok(Some(recorded)) => recorded,
            Ok(None) => return false,
            Err(refusal) => {
                log::info!("the anchors read were not kept in the machine's profile: {:?}", refusal.reason);
                return false;
            }
        };
        if next != profiles {
            self.set_profiles(next.clone());
            self.save_profiles(next);
        }
        for model in models {
            if !held.contains(&model) {
                self.put_model(model, false);
            }
        }
        true
    }

    /// Writes the profiles; a failed write is a notice. Shutdown waits for it.
    fn save_profiles(&mut self, profiles: Profiles) {
        let storage = self.services.storage.clone();
        let inbox = self.inbox.clone();
        let task = self.spawn(async move {
            if let Err(error) = storage.save_profiles(profiles).await {
                let message = LibraryReason::ProfilesUnsaved { error: error.to_string() };
                inbox
                    .post(Event::Done(Box::new(move |core: &mut Core| {
                        core.notice(NoticeLevel::Warning, message)
                    })))
                    .await;
            }
        });
        self.io_tasks.push(task);
    }

    /// Applies a profile edit: keeps and saves the profiles.
    pub(super) fn edit_profiles(&mut self, edit: &ProfileEdit) -> Result<(), Refusal> {
        let Some(profiles) = self.state.libraries.profiles.clone() else {
            return Err(Refusal::new(LOADING));
        };
        let next = self.services.profiles.apply(&profiles, edit)?;
        if next == profiles {
            return Ok(());
        }
        self.set_profiles(next.clone());
        self.save_profiles(next);
        Ok(())
    }

    /// The Device page's profile commands.
    pub(super) fn device_profiles(&mut self, cmd: DeviceCmd) {
        let result = match cmd {
            DeviceCmd::Profiles(edit) => self.edit_profiles(&edit),
            DeviceCmd::UseProfile(profile) => self.use_profile(&profile),
            _ => Ok(()),
        };
        if let Err(refusal) = result {
            self.refuse_with(refusal.reason);
        }
    }

    /// The project's machine becomes the profile's: every setup on it, or on none, is set up for
    /// it, each on the machine model it is on.
    pub(super) fn use_profile(&mut self, profile: &str) -> Result<(), Refusal> {
        let Some(profiles) = self.state.libraries.profiles.clone() else {
            return Err(Refusal::new(LOADING));
        };
        let edit = self.services.profiles.use_profile(&profiles, profile)?;
        self.edit(edit);
        Ok(())
    }

    /// The Prepare page's: a setup set up on a machine model, a Models library model added to a
    /// setup.
    pub(super) fn setup_assembly(&mut self, cmd: PrepareCmd) {
        let made = match &cmd {
            PrepareCmd::UseMachine { setup: plate, model } => self.machine_use(plate, model),
            PrepareCmd::AddModel { setup: plate, model } => self.add_model_use(plate, model),
            _ => return,
        };
        match made {
            Ok(edit) => self.edit(edit),
            Err(refusal) => self.refuse_with(refusal.reason),
        }
    }

    /// An occurrence of the Models library's model `id` added to the setup, on the table's Origin, with
    /// the model the project then keeps.
    fn add_model_use(&self, plate: &SetupId, id: &str) -> Result<Edit, Refusal> {
        let list = self.state.model_library.list.as_deref().unwrap_or_default();
        let info = list
            .iter()
            .find(|model| model.id == id)
            .ok_or_else(|| Refusal::new(LibraryReason::ModelNotInLibrary))?;
        let held = self.state.workspace.outline.setup(plate);
        let table = match held {
            Some(held) => held.table.clone().ok_or_else(|| Refusal::new(NO_DEFINITION))?,
            None => return Err(Refusal::new(LibraryReason::SetupGone)),
        };
        let taken = |use_id: &str| held.is_some_and(|held| held.use_node(use_id).is_some());
        let mut n = 1;
        while taken(&format!("{}-{n}", info.key)) {
            n += 1;
        }
        let use_id = format!("{}-{n}", info.key);
        let on = Relation::Joint {
            to: GeometryRef::new(&table, Entity::Origin),
            origin: OwnRef::default(),
            offset: Default::default(),
        };
        let member = occurrence_of(&info.model, &use_id, on);
        let edit = OccurrenceEdit::Add { member: Box::new(member) };
        Ok(Edit::Occurrence {
            setup: plate.clone(),
            edit: Box::new(edit),
            model: Some(Box::new(info.model.clone())),
        })
    }

    /// The setup set up on the Models library's machine model `id`.
    fn machine_use(&self, plate: &SetupId, id: &str) -> Result<Edit, Refusal> {
        let list = self.state.model_library.list.as_deref().unwrap_or_default();
        let info = list
            .iter()
            .find(|model| model.id == id)
            .ok_or_else(|| Refusal::new(LibraryReason::ModelNotInLibrary))?;
        Ok(Edit::SetupMachine { setup: plate.clone(), model: Box::new(info.model.clone()) })
    }

    /// A newly connected device gets its own profile, made from its machine definition once
    /// (`ProfileEdit::AdoptDevice`).
    pub(super) fn profiles_follow_connection(&mut self) {
        let Some(device) = self.state.machine.snapshot.connection.device.clone() else {
            self.state.device.profile_tried = None;
            return;
        };
        let id = format!("{}:{}", device.model, device.name);
        if self.state.libraries.profiles.is_none()
            || self.state.device.profile_tried.as_deref() == Some(id.as_str())
        {
            return;
        }
        // Tried once per device: a refusal or a failed save is not tried again each snapshot.
        self.state.device.profile_tried = Some(id.clone());
        let known = self
            .state
            .libraries
            .profile_outline
            .as_ref()
            .is_some_and(|outline| outline.profile(&id).is_some());
        if known {
            return;
        }
        let edit = ProfileEdit::AdoptDevice { id, name: device.name, model: device.model };
        if let Err(refusal) = self.edit_profiles(&edit) {
            log::info!("the connected machine's profile was not made: {:?}", refusal.reason);
        }
    }
}
