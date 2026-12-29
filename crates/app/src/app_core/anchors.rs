//! The anchors: Read anchors and Write anchors (each a task, never retried), editing the machine
//! positions, Probe anchor, Save as anchor's choices, and the setups following each read.

use std::collections::BTreeMap;

use openspindle_ports::{
    AnchorConfiguration, AnchorPosition, JobMeasurement, MachineReason, ProbingTask, WriteAnchorsRequest,
    WriteAnchorsResult,
};

// The core's own types and imports (`Core`, `Event`, the ports and the state).
use super::*;

/// What a read or write of the anchors came back with.
pub(super) enum AnchorsDone {
    Read(Result<AnchorConfiguration, MachineError>),
    /// A write, and the anchor Save as anchor kept the position as (None for Edit's).
    Written(Result<WriteAnchorsResult, MachineError>, Option<String>),
}

impl Core {
    pub(super) fn anchors(&mut self, cmd: MachineCmd) {
        let machine = self.services.machine.clone();
        let inbox = self.inbox.clone();
        match cmd {
            MachineCmd::ReadAnchors => {
                if self.state.anchors.reading || self.state.machine.snapshot.anchors.reading {
                    return self.refuse_with(MachineReason::WaitAnchorsRead);
                }
                let task = self.new_task("Read anchors");
                self.state.anchors.reading = true;
                self.spawn_machine(task, async move {
                    let result = machine.read_anchors().await;
                    let done =
                        Box::new(move |core: &mut Core| core.anchors_done(task, AnchorsDone::Read(result)));
                    inbox.post(Event::Done(done)).await;
                });
            }
            MachineCmd::WriteAnchors(request) => self.write_anchors(request),
            _ => {}
        }
    }

    /// Writes the anchors: from Edit's confirmation, which closes, or from Save as anchor's,
    /// which stays open until they are written.
    fn write_anchors(&mut self, request: WriteAnchorsRequest) {
        let saved_as = match &self.state.shell.dialog {
            Some(Dialog::SaveAsAnchor { .. }) => Some(self.save_anchor_name()),
            Some(Dialog::WriteAnchors(_)) => {
                self.state.shell.dialog = None;
                None
            }
            _ => None,
        };
        let task = self.new_task("Write anchors");
        self.state.anchors.writing = true;
        self.state.machine.in_flight = Some((task, "Write anchors"));
        let machine = self.services.machine.clone();
        let inbox = self.inbox.clone();
        self.spawn_machine(task, async move {
            let result = machine.write_anchors(request).await;
            let done = Box::new(move |core: &mut Core| {
                core.anchors_done(task, AnchorsDone::Written(result, saved_as))
            });
            inbox.post(Event::Done(done)).await;
        });
    }

    /// The name of the device anchor Save as anchor chose: its first unless another was chosen.
    fn save_anchor_name(&self) -> String {
        let anchors = self.state.machine.snapshot.anchors.value.as_ref().map(|value| &value.anchors);
        let choice = self.state.anchors.save.choice.as_deref();
        anchors
            .and_then(|anchors| {
                anchors
                    .iter()
                    .find(|anchor| choice == Some(format!("device:{}", anchor.id).as_str()))
                    .or_else(|| anchors.first())
            })
            .map_or_else(|| "the anchor".to_owned(), |anchor| anchor.name.clone())
    }

    /// A read or write ended: nothing is retried; the user hears how it went.
    pub(super) fn anchors_done(&mut self, task: TaskId, done: AnchorsDone) {
        if self.state.machine.in_flight.is_some_and(|(running, _)| running == task) {
            self.state.machine.in_flight = None;
        }
        let by_user = self.tasks.started.get(&task).is_some_and(|&count| count != self.tasks.interrupts);
        match done {
            AnchorsDone::Read(result) => {
                self.state.anchors.reading = false;
                match result {
                    Ok(_) => self.finish_task(task, TaskStatus::Succeeded),
                    Err(error) => self.anchors_failed(task, "Read anchors", error, by_user),
                }
            }
            AnchorsDone::Written(result, saved_as) => {
                self.state.anchors.writing = false;
                match result {
                    Ok(written) => {
                        self.finish_task(task, TaskStatus::Succeeded);
                        let (message, restart) = match saved_as {
                            Some(name) => {
                                if matches!(self.state.shell.dialog, Some(Dialog::SaveAsAnchor { .. })) {
                                    self.state.shell.dialog = None;
                                }
                                (MachineReason::SavedAnchorAs { name }, MachineReason::ResetForAnchor)
                            }
                            None => {
                                self.state.anchors.editing = None;
                                (MachineReason::AnchorsWritten, MachineReason::ResetForAnchors)
                            }
                        };
                        self.notice(NoticeLevel::Info, message);
                        if written.after_restart
                            && let Some(notice) = self.state.notices.back_mut()
                        {
                            notice.description = Some(restart.into());
                        }
                    }
                    Err(error) => self.anchors_failed(task, "Write anchors", error, by_user),
                }
            }
        }
        self.bump();
    }

    fn anchors_failed(&mut self, task: TaskId, label: &str, error: MachineError, by_user: bool) {
        self.finish_task(task, machine_status(&error));
        match error {
            MachineError::Cancelled if by_user => {}
            MachineError::Unverified(message) => self.notice(
                NoticeLevel::Warning,
                format!("{label}: It may have run: check the machine before trying again. {message}"),
            ),
            error => self.notice(NoticeLevel::Error, format!("{label}: {error}")),
        }
    }

    /// Edit, its drafts, and Probe anchor, as the anchors' rules allow them
    /// (`availability::anchors`).
    pub(super) fn anchors_device(&mut self, cmd: DeviceCmd) {
        match cmd {
            DeviceCmd::AnchorsEdit(true) => {
                let Some(read) = &self.state.machine.snapshot.anchors.value else { return };
                let drafts: BTreeMap<String, [f64; 2]> =
                    read.anchors.iter().map(|anchor| (anchor.id.clone(), [anchor.x, anchor.y])).collect();
                self.state.anchors.editing = Some(drafts);
            }
            DeviceCmd::AnchorsEdit(false) => self.state.anchors.editing = None,
            DeviceCmd::AnchorDraft { id, position } => {
                if let Some(drafts) = &mut self.state.anchors.editing
                    && let Some(draft) = drafts.get_mut(&id)
                    && position.iter().all(|value| value.is_finite())
                {
                    *draft = position.map(micrometre);
                }
            }
            DeviceCmd::ProbeAnchor => self.probe_anchor(),
            _ => {}
        }
    }

    /// Adds the "Probe anchor" setup (the starter setup stays as a setup of the user's own) and
    /// opens the Job tab to run it.
    fn probe_anchor(&mut self) {
        let outline = self.state.workspace.outline.clone();
        let Some(plate) = outline.probe_anchor.as_ref().and_then(|probe| probe.setup.as_ref()) else {
            return;
        };
        let mut edits: Vec<Edit> = outline
            .setups
            .iter()
            .filter(|item| item.example)
            .map(|item| Edit::SetupKeep { setup: item.id.clone() })
            .collect();
        edits.push(Edit::SetupsAdd { setups: vec![plate.clone()], select: true });
        let revision = self.state.workspace.doc.clone();
        self.edit(Edit::Batch { edits });
        if self.state.workspace.doc.same(&revision) {
            return;
        }
        self.state.shell.page = Page::Job;
    }

    /// Save as anchor's anchor and whether the others follow, for the dialog on show.
    pub(super) fn save_anchor(&mut self, cmd: JobCmd) {
        if !matches!(self.state.shell.dialog, Some(Dialog::SaveAsAnchor { .. })) {
            return;
        }
        self.saved_for_dialog();
        let save = &mut self.state.anchors.save;
        match cmd {
            JobCmd::SaveAnchorChoice(choice) => save.choice = Some(choice),
            JobCmd::SaveAnchorFollow(follow) => save.follow = Some(follow),
            _ => {}
        }
        self.move_saved();
    }

    /// Save as anchor's choices start again for another dialog; true when they did.
    fn saved_for_dialog(&mut self) -> bool {
        let Some(Dialog::SaveAsAnchor { setup: plate, position }) = &self.state.shell.dialog else {
            return false;
        };
        let save = &mut self.state.anchors.save;
        if save.dialog.as_ref().is_some_and(|(p, at)| p == plate && at == position) {
            return false;
        }
        *save = Default::default();
        save.dialog = Some((plate.clone(), *position));
        true
    }

    /// The device's anchors as Save as anchor would leave them, from the workspace, for the
    /// position its choices are for.
    fn move_saved(&mut self) {
        let Some((_, position)) = &self.state.anchors.save.dialog else {
            return;
        };
        let read = self.state.machine.snapshot.anchors.value.as_ref();
        let save = &self.state.anchors.save;
        let anchors: Vec<AnchorPosition> = read
            .map(|read| {
                read.anchors.iter().map(|a| AnchorPosition { id: a.id.clone(), x: a.x, y: a.y }).collect()
            })
            .unwrap_or_default();
        let chosen = read.and_then(|read| {
            read.anchors
                .iter()
                .find(|anchor| save.choice.as_deref() == Some(format!("device:{}", anchor.id).as_str()))
                .or_else(|| read.anchors.first())
        });
        let follow = save.follow.unwrap_or(true);
        let found = position.map(micrometre);
        let moved = chosen.and_then(|chosen| {
            self.services.workspace.moved_anchors(&anchors, &chosen.id, found, follow).map(|moved| {
                moved
                    .into_iter()
                    .map(|anchor| AnchorPosition {
                        x: micrometre(anchor.x),
                        y: micrometre(anchor.y),
                        ..anchor
                    })
                    .collect()
            })
        });
        let fetched = read.map(|read| read.fetched_at);
        let save = &mut self.state.anchors.save;
        save.moved = moved;
        save.moved_from = fetched;
        self.bump();
    }

    /// Each pump: setups on the connected device follow each read of its anchors, once per
    /// read, and a job's measurements are looked at once for a corner or centre found.
    pub(super) fn follow_anchors(&mut self) {
        self.find_probed();
        self.find_inspected();
        let fetched = self.state.machine.snapshot.anchors.value.as_ref().map(|read| read.fetched_at);
        if self.saved_for_dialog() || self.state.anchors.save.moved_from != fetched {
            self.move_saved();
        }
        if self.state.work.is(&Work::OpenProject) {
            return;
        }
        let snapshot = &self.state.machine.snapshot;
        let (Some(device), Some(read)) = (&snapshot.connection.device, &snapshot.anchors.value) else {
            return;
        };
        // Which setups could take the read and which have: a setup added, imported into or set up
        // again since (its anchors back to its machine definition's) follows the same read. Compared without
        // allocating: this runs on every snapshot.
        let plates = followers(&self.state.workspace.outline, &device.machine_id());
        let followed = self.state.anchors.followed.as_ref().is_some_and(|(id, at, count)| {
            *at == read.fetched_at
                && *count == plates
                && id.strip_prefix(device.model.as_str()).and_then(|rest| rest.strip_prefix(':'))
                    == Some(device.name.as_str())
        });
        if followed {
            return;
        }
        let (device, configuration) = (device.clone(), read.clone());
        let id = device.machine_id();
        self.state.anchors.followed = Some((id.clone(), configuration.fetched_at, plates));
        // The read goes into the machine models of the user's own its setups are on; a project on
        // the machine, or on none yet, is set up for it, each setup on the machine model it is on,
        // and its setups put their table's origin at the machine's Anchor 1, whatever model.
        let project = self.state.workspace.outline.project_device.clone();
        self.record_read(&device, &configuration);
        if project.as_ref().is_none_or(|project| *project == id) {
            self.edit(Edit::SetupsMachine { device: Some(id.clone()) });
        }
        self.edit(Edit::AnchorsFollow { device: id, read: configuration });
        self.bump();
    }

    /// Setups on the connected device follow each reading of its tool setter, once per reading
    /// (and again for setups set up on it since), as they follow its anchors: what places
    /// machine Z on their beds.
    pub(super) fn follow_tool_setter(&mut self) {
        if self.state.work.is(&Work::OpenProject) {
            return;
        }
        let snapshot = &self.state.machine.snapshot;
        let (Some(device), Some(reading)) = (&snapshot.connection.device, snapshot.tool_setter) else {
            return;
        };
        // Compared without allocating: this runs on every snapshot.
        let is_device = |id: &str| {
            id.strip_prefix(device.model.as_str()).and_then(|rest| rest.strip_prefix(':'))
                == Some(device.name.as_str())
        };
        // The setups on the device: one set up on it since (following its anchors, a profile) or
        // imported into again follows the same reading.
        let plates = setter_followers(&self.state.workspace.outline, is_device);
        let followed = self
            .state
            .anchors
            .tool_setter_followed
            .as_ref()
            .is_some_and(|(id, at, count)| *at == reading.read_at && *count == plates && is_device(id));
        if followed {
            return;
        }
        let device = device.machine_id();
        self.state.anchors.tool_setter_followed = Some((device.clone(), reading.read_at, plates));
        self.edit(Edit::ToolSetterFollow { device, reading });
        self.bump();
    }
}

/// The setups on `device`, or on none, that could follow its anchors, and which of them have
/// (their setup places the machine), as one number: it changes when a setup is added, removed,
/// imported into or set up again.
fn followers(outline: &openspindle_ports::Outline, device: &str) -> usize {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::hash::DefaultHasher::new();
    for plate in &outline.setups {
        let on = plate.assembly.device_id.as_deref();
        if on.is_none() || on == Some(device) {
            plate.id.hash(&mut hasher);
            plate.assembly.machine_table.is_some().hash(&mut hasher);
        }
    }
    hasher.finish() as usize
}

/// The setups on the device `is_device` names that follow its tool setter, and which of them have
/// (their table's height on the machine is known), as one number: it changes when a setup is
/// added, removed, imported into or set up again.
fn setter_followers(outline: &openspindle_ports::Outline, is_device: impl Fn(&str) -> bool) -> usize {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::hash::DefaultHasher::new();
    for plate in &outline.setups {
        if plate.assembly.device_id.as_deref().is_some_and(&is_device) {
            plate.id.hash(&mut hasher);
            plate.assembly.machine_table.is_some_and(|table| table.z_known()).hash(&mut hasher);
        }
    }
    hasher.finish() as usize
}

impl Core {
    /// Where the job of the setup this app ran found a corner or centre, once per new
    /// measurement: its last 3D probing's contacts, as the workspace reads them.
    fn find_probed(&mut self) {
        let Some(job) = &self.state.machine.snapshot.job else {
            return;
        };
        // A routine's contacts fill in its one measurement as they come.
        let count = job.measurements.len();
        let contacts = job.measurements.iter().rev().find_map(|m| match m {
            JobMeasurement::Contacts { contacts, .. } => Some(contacts.len()),
            _ => None,
        });
        let touches = contacts.unwrap_or(0);
        if self
            .state
            .anchors
            .found_in
            .as_ref()
            .is_some_and(|(id, n, c)| *id == job.id && *n == count && *c == touches)
        {
            return;
        }
        let key = (job.id.clone(), count, touches);
        let plate =
            self.state.job.last_run.as_ref().filter(|run| run.id == job.id).map(|run| run.setup.clone());
        let contacts = job.measurements.iter().rev().find(|m| matches!(m, JobMeasurement::Contacts { .. }));
        let operation = match contacts {
            Some(JobMeasurement::Contacts { operation: Some(operation), .. }) => {
                Some(OperationId::new(operation.clone()))
            }
            _ => None,
        };
        // Only an origin probing's contacts find a corner or centre: an inspection's never do.
        let origin = plate.as_ref().is_some_and(|plate| {
            named_task(&self.state.workspace.outline, plate, contacts) == Some(ProbingTask::Origin)
        });
        let found = match (plate, contacts) {
            (Some(plate), Some(measurement)) if origin => {
                let engine = &self.services.workspace;
                engine.probe_found(&self.state.workspace.doc, &plate, measurement).map(|at| (plate, at))
            }
            _ => None,
        };
        self.state.anchors.found_in = Some(key);
        if self.state.anchors.found != found {
            // Save as anchor starts from its defaults for what was found, worked out now.
            if let Some(found) = &found {
                let save = &mut self.state.anchors.save;
                *save = Default::default();
                save.dialog = Some(found.clone());
                self.move_saved();
            }
            // What it found stays in the project as a measurement.
            let kept = found.as_ref().zip(operation.as_ref()).and_then(|((plate, at), operation)| {
                super::coordinates::found_in_job(&self.state, plate, operation, *at)
            });
            self.state.anchors.found = found;
            if let Some(edit) = kept {
                self.edit(edit);
            }
            self.bump();
        }
    }
}

impl Core {
    /// What the job of the setup this app ran measured in its inspection, once per new
    /// measurement: its latest contacts, as the workspace reads them (`inspection`). Kept in the
    /// job's state for its stage; nothing pauses for it.
    fn find_inspected(&mut self) {
        let Some(job) = &self.state.machine.snapshot.job else {
            return;
        };
        let count = job.measurements.len();
        let contacts = job.measurements.iter().rev().find(|m| matches!(m, JobMeasurement::Contacts { .. }));
        let touches = match contacts {
            Some(JobMeasurement::Contacts { contacts, .. }) => contacts.len(),
            _ => 0,
        };
        if self
            .state
            .job
            .inspected_in
            .as_ref()
            .is_some_and(|(id, n, c)| *id == job.id && *n == count && *c == touches)
        {
            return;
        }
        let key = (job.id.clone(), count, touches);
        let plate =
            self.state.job.last_run.as_ref().filter(|run| run.id == job.id).map(|run| run.setup.clone());
        // Only an inspection's contacts are measured: an origin probing's never are.
        let inspection = plate.as_ref().is_some_and(|plate| {
            named_task(&self.state.workspace.outline, plate, contacts) == Some(ProbingTask::Inspection)
        });
        let report = match (plate, contacts) {
            (Some(plate), Some(measurement)) if inspection => {
                self.services.workspace.inspection(&self.state.workspace.doc, &plate, measurement)
            }
            _ => None,
        };
        self.state.job.inspected_in = Some(key);
        if self.state.job.inspection != report {
            self.state.job.inspection = report;
            self.bump();
        }
    }
}

/// The task of the setup's probing operation that made `contacts`, as the job names it; None
/// without contacts, or for contacts the job named after no operation of the setup.
fn named_task(outline: &Outline, plate: &SetupId, contacts: Option<&JobMeasurement>) -> Option<ProbingTask> {
    let Some(JobMeasurement::Contacts { operation: Some(operation), .. }) = contacts else { return None };
    outline.setup(plate)?.operations.iter().find(|item| item.id.as_str() == operation)?.task
}

/// To the micrometre, as anchors are stored.
fn micrometre(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}
