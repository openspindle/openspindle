//! A setup's Read anchors fix: reads the connected device's anchors, keeps the read in the
//! device's profile and sets the project up for it. It only reads the
//! machine; the setup's work origin stays as it is.

// The core's own types and imports (`Core`, `Event`, the ports and the state).
use super::*;
use crate::state::AnchorsRead;

impl Core {
    /// Starts a setup's Read anchors fix: the anchors read, then its project set up for the
    /// device.
    pub(super) fn read_setup_anchors_start(&mut self, plate: SetupId) {
        let anchors_before = self.state.machine.snapshot.anchors.value.as_ref().map(|value| value.fetched_at);
        let project_device = self.state.workspace.outline.project_device.clone();
        self.machine(MachineCmd::ReadAnchors);
        let Some(Exec { refused: None, task: Some(task), .. }) = &self.exec else { return };
        let session = self.session;
        self.state.setup.anchors_read =
            Some(AnchorsRead { setup: plate, task: *task, anchors_before, project_device, session });
    }

    /// After the snapshot: once the read has succeeded and its anchors have reached the
    /// snapshot, the device's profile keeps them and the project takes it. Once: a failed read
    /// only ends it, and nothing is retried.
    pub(super) fn setup_anchors_read(&mut self) {
        let Some(read) = &self.state.setup.anchors_read else { return };
        let status =
            self.state.tasks.iter().find(|record| record.id == read.task).map(|record| &record.status);
        match status {
            Some(TaskStatus::Running) => return,
            Some(TaskStatus::Succeeded) => {
                let fetched =
                    self.state.machine.snapshot.anchors.value.as_ref().map(|value| value.fetched_at);
                if fetched == read.anchors_before {
                    return;
                }
            }
            _ => {
                self.state.setup.anchors_read = None;
                return;
            }
        }
        let Some(read) = self.state.setup.anchors_read.take() else { return };
        self.take_device_profile(&read);
        self.bump();
    }

    /// The read kept in the connected machine's profile and read into the machine models of the
    /// user's own its setups are on, as the machine sync keeps each read (`record_read`), then the
    /// project set up for that profile (every setup for it) while it is still the project the read
    /// was for, its setup is still there and the profile holds this read.
    fn take_device_profile(&mut self, read: &AnchorsRead) {
        let snapshot = &self.state.machine.snapshot;
        let (Some(device), Some(configuration)) =
            (snapshot.connection.device.clone(), snapshot.anchors.value.clone())
        else {
            return;
        };
        let id = device.machine_id();
        let fetched_at = configuration.fetched_at;
        if !self.record_read(&device, &configuration) {
            return;
        }
        let workspace = &self.state.workspace;
        let current = !self.state.work.is(&Work::OpenProject)
            && read.session == self.session
            && workspace.outline.project_device == read.project_device
            && workspace.outline.setup(&read.setup).is_some();
        if current
            && self.profile_holds_read(&id, fetched_at)
            && let Err(refusal) = self.use_profile(&id)
        {
            log::info!("the project was not set up for {id}: {:?}", refusal.reason);
        }
    }

    /// Whether the profile `id` holds the anchors read at `fetched_at` from its device,
    /// as its outline says (rebuilt by the edit that recorded them).
    fn profile_holds_read(&self, id: &str, fetched_at: f64) -> bool {
        self.state.libraries.profile_outline.as_ref().is_some_and(|outline| {
            outline.profiles.iter().any(|profile| {
                profile.id == id && profile.read_anchors_at.map(|at| at as f64) == Some(fetched_at)
            })
        })
    }
}
