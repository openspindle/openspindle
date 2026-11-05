//! A flow's run: sent as Job's Run is, followed to its end, and the work offset put back after it.

use super::*;
use openspindle_ports::FlowReason;
use openspindle_ports::MachineReason;

impl Core {
    /// Sends the compiled program as Job's Run sends a setup's: a fresh id, the setup's assists,
    /// the simulator's bed first, and never once a Stop, Disconnect, Connect or Reset came since.
    pub(super) fn flow_run(&mut self) {
        let Some(flow) = &self.state.prepare.flow else { return self.refuse_with(NO_FLOW) };
        if flow.spec.run == FlowRunMode::Touches {
            return self.flow_touch_start();
        }
        let FlowRun::Ready { program, .. } = &flow.run else {
            return self.refuse_with(FlowReason::Preparing);
        };
        let program = program.clone();
        // The work offset to put back after the run, read right before it starts: Run is refused
        // without one (`check`), and never runs keeping the probe's zero against the choice.
        let before = match flow.set_work_offset {
            true => None,
            false => match work_offset(&self.state.machine.snapshot) {
                Some(zero) => Some(zero),
                None => return self.refuse_with(NO_WORK_OFFSET),
            },
        };
        // The Run click's origin, which a restore after the run is sent under: never assumed.
        let Some(origin) = self.exec.as_ref().map(|exec| exec.origin.clone()) else {
            return self.refuse_with(FlowReason::NoAsker);
        };
        let plate = flow.subject.setup();
        let outline = &self.state.workspace.outline;
        let plate_outline = outline.setup(plate);
        let name = format!("{} – {}", outline.name, subject_name(plate_outline, &flow.subject));
        let assists = plate_outline.map(|plate| plate.assembly.assists);
        let bed =
            self.state.toolpaths.get(plate).and_then(|slot| slot.ready()).and_then(|data| data.simulated_bed);
        // A fresh UUID per Run: the controller never replays a used id.
        let id = uuid::Uuid::new_v4().to_string();
        // The Tool step made sure the machine holds the probe: its tool change changes nothing.
        let request = RunRequest {
            id: id.clone(),
            name,
            source: program.source.to_string(),
            assists,
            keep_tool: Some(true),
            contacts: program.contacts.iter().map(|operation| operation.as_str().to_owned()).collect(),
            start_line: None,
        };
        let task = self.send_run(request, bed);
        if let Some(flow) = &mut self.state.prepare.flow {
            flow.run = FlowRun::Running { request: id, task, origin, before };
        }
    }

    /// While the run goes: it ends with its job, or when it was never sent, the machine went into
    /// alarm or the connection was lost. Nothing retries.
    pub(super) fn flow_run_follow(&mut self) -> bool {
        let Some(FlowRun::Running { request, task, origin, before }) =
            self.state.prepare.flow.as_ref().map(|flow| &flow.run)
        else {
            return false;
        };
        let (origin, before) = (origin.clone(), *before);
        // What a run that keeps the work offset compares what it found with.
        let planned = before.and_then(|_| self.planned_origin());
        let snapshot = &self.state.machine.snapshot;
        let job = snapshot.job.as_ref().filter(|job| job.id == *request);
        let ended: Option<Result<FlowOutcome, Reason>> = match job {
            Some(job) if job.phase.is_terminal() => Some(match job.phase {
                JobPhase::Completed => Ok(FlowOutcome {
                    work_offset: work_offset(snapshot),
                    restored: None,
                    inspection: None,
                    planned,
                }),
                phase => Err(job_error(job, phase)),
            }),
            _ if !snapshot.is_connected() => Some(Err(MachineReason::ConnectionLostInRun.into())),
            _ if snapshot.telemetry.as_ref().is_some_and(|t| t.state == MachineState::Alarm) => {
                Some(Err(alarm(snapshot)))
            }
            Some(_) => None,
            // Not on the machine: whether the Run task ended without sending it.
            None => {
                match self.state.tasks.iter().find(|record| record.id == *task).map(|record| &record.status) {
                    Some(TaskStatus::Failed(reason) | TaskStatus::Unverified(reason)) => {
                        Some(Err(reason.clone()))
                    }
                    Some(TaskStatus::Cancelled) => Some(Err(FlowReason::Cancelled.into())),
                    None => Some(Err(FlowReason::NotSent.into())),
                    Some(TaskStatus::Running | TaskStatus::Succeeded) => None,
                }
            }
        };
        let Some(ended) = ended else { return false };
        let run = match ended {
            Ok(outcome) => {
                // The found position is read for the outcome and stored first; the work offset
                // from before is put back only then.
                self.flow_finished(&outcome);
                match before {
                    Some(before) => FlowRun::Restoring(Restoring {
                        outcome,
                        before,
                        origin,
                        since: self.clock.now(),
                        task: None,
                        answered: None,
                    }),
                    None => FlowRun::Done(Ok(outcome)),
                }
            }
            Err(reason) => {
                if let Some(before) = before {
                    self.offer_restore(before, None);
                }
                FlowRun::Done(Err(reason))
            }
        };
        if let Some(flow) = &mut self.state.prepare.flow {
            flow.run = run;
        }
        true
    }

    /// Where the flow's setup plans its work origin on the machine: the origin of the WCS its
    /// composition places on its bed, where the setup's table is on the machine
    /// (`SetupOutline::machine_table`, from the anchors and the tool setter read from it).
    pub(super) fn planned_origin(&self) -> Option<[f64; 3]> {
        let flow = self.state.prepare.flow.as_ref()?;
        let held = self.state.workspace.outline.setup(flow.subject.setup())?;
        held.assembly.machine_table?.to_machine(held.wcs?.origin)
    }

    /// After a run that found its result: what it found stored under the name it was given.
    pub(super) fn flow_finished(&mut self, outcome: &FlowOutcome) {
        let Some(flow) = &self.state.prepare.flow else { return };
        if let Some(edit) = super::coordinates::stored(&self.state, flow, outcome) {
            self.edit(edit);
        }
    }

    /// Puts the machine's work offset back where it was before the run, when Override WCS
    /// was off (the user's Run click asked for it):
    ///
    /// - The work offset (the active work coordinate system's, normally G54: telemetry
    ///   `work_origin`) was read right before the run started.
    /// - Only after a run that ended successfully, and once the found position was read for the
    ///   outcome and stored, exactly one SetWorkOffset with that X, Y and Z is sent, under the Run
    ///   click's own origin, as soon as the machine takes it (within `RESTORE_WAIT`).
    /// - Its answer is then checked against the work offset the machine reports (within
    ///   `RESTORE_CHECK`). Nothing is retried.
    /// - If it fails, or the run ended any other way (failed, Stop, alarm, disconnect), or a
    ///   Stop, Disconnect, Connect, Reset or an alarm comes before it is confirmed, nothing is
    ///   sent by itself: a notice says where work offset is now and was before, with Restore,
    ///   which the user clicks to send the same SetWorkOffset once (while on the same connection).
    /// - The flow stays open (Cancel refused, Stop allowed) until the restore is confirmed or has
    ///   failed, so the flow's gate on agents' machine commands covers it.
    pub(super) fn flow_restore_follow(&mut self) -> bool {
        let Some(FlowRun::Restoring(restoring)) = self.state.prepare.flow.as_ref().map(|flow| &flow.run)
        else {
            return false;
        };
        let restoring = restoring.clone();
        let now = self.clock.now();
        let snapshot = &self.state.machine.snapshot;
        let [x, y, z] = restoring.before;
        if !snapshot.is_connected() {
            self.flow_restored(Err(MachineReason::ConnectionLost.into()));
            return true;
        }
        if snapshot.telemetry.as_ref().is_some_and(|t| t.state == MachineState::Alarm) {
            self.flow_restored(Err(alarm(snapshot)));
            return true;
        }
        if let Some(answered) = restoring.answered {
            let reported = work_offset(snapshot);
            if reported.is_some_and(|zero| same_work_offset(&self.state, zero, restoring.before)) {
                self.flow_restored(Ok(()));
                return true;
            }
            if now.duration_since(answered) < RESTORE_CHECK {
                return false;
            }
            self.flow_restored(Err(FlowReason::WorkOffsetAt { at: reported }.into()));
            return true;
        }
        if restoring.task.is_some() {
            return false;
        }
        let command = MachineCommand::SetWorkOffset { x, y, z: Some(z) };
        let allowed = availability(&self.state, &Command::Machine(MachineCmd::Command(command.clone())));
        if !allowed.allowed {
            if now.duration_since(restoring.since) < RESTORE_WAIT {
                return false;
            }
            self.flow_restored(Err(allowed.reason.unwrap_or_else(|| MachineReason::NotAvailable.into())));
            return true;
        }
        let task = match self.machine_command_as(restoring.origin.clone(), command) {
            Ok(task) => task,
            Err(reason) => {
                self.flow_restored(Err(reason));
                return true;
            }
        };
        if let Some(FlowRun::Restoring(restoring)) =
            self.state.prepare.flow.as_mut().map(|flow| &mut flow.run)
        {
            restoring.task = Some(task);
        }
        true
    }

    /// Machine task `task` ended: when it was the flow's restore, its answer (checked against
    /// the telemetry next), or its failure.
    pub(in crate::app_core) fn flow_restore_done(&mut self, task: TaskId, result: &Result<(), MachineError>) {
        let now = self.clock.now();
        let Some(FlowRun::Restoring(restoring)) = self.state.prepare.flow.as_mut().map(|flow| &mut flow.run)
        else {
            return;
        };
        if restoring.task != Some(task) {
            return;
        }
        match result {
            Ok(()) => restoring.answered = Some(now),
            Err(error) => self.flow_restored(Err(error.to_string().into())),
        }
    }

    /// A Stop, Disconnect, Connect or Reset came: a restore not yet confirmed ends, offering
    /// Restore, and its SetWorkOffset's answer, if one was sent, is no longer waited for.
    pub(in crate::app_core) fn flow_restore_interrupted(&mut self) {
        let restoring =
            self.state.prepare.flow.as_ref().is_some_and(|flow| matches!(flow.run, FlowRun::Restoring(_)));
        if restoring {
            self.flow_restored(Err(FlowReason::Interrupted.into()));
        }
    }

    /// The restore ended: the run is done, with whether the work offset was put back; a failed one
    /// offers Restore.
    pub(super) fn flow_restored(&mut self, restored: Result<(), Reason>) {
        let Some(flow) = &mut self.state.prepare.flow else { return };
        let FlowRun::Restoring(restoring) = &flow.run else { return };
        let (before, mut outcome) = (restoring.before, restoring.outcome.clone());
        let failed = restored.as_ref().err().cloned();
        outcome.restored = Some(restored);
        flow.run = FlowRun::Done(Ok(outcome));
        if let Some(reason) = failed {
            self.offer_restore(before, Some(reason));
        }
    }

    /// A notice of where work offset is now and was before the run, with Restore, which sends that
    /// SetWorkOffset once when the user clicks it. None when it is where it was. Restore is for
    /// this connection's machine alone: without one it is not offered, and it goes with it
    /// (`Restore::follow`).
    pub(super) fn offer_restore(&mut self, before: [f64; 3], reason: Option<Reason>) {
        let now = work_offset(&self.state.machine.snapshot);
        if now.is_some_and(|zero| same_work_offset(&self.state, zero, before)) {
            return;
        }
        let connection = self.state.machine.snapshot.connection.id.clone();
        let message = FlowReason::WorkOffsetMoved { now, before };
        let [x, y, z] = before;
        let restore =
            Command::Machine(MachineCmd::Command(MachineCommand::SetWorkOffset { x, y, z: Some(z) }));
        let offered = connection.is_some();
        self.notice_with(NoticeLevel::Warning, message, |notice| {
            notice.expires_after = None;
            notice.description = reason;
            if offered {
                notice.action = Some(restore);
                notice.action_label = Some("Restore".to_owned());
            }
        });
        if offered {
            self.restore.offer = connection;
        }
    }
}

/// The interactive run's Restore offer: the connection its notices were offered on.
#[derive(Default)]
pub(in crate::app_core) struct Restore {
    offer: Option<String>,
}

impl Area for Restore {
    /// Drops the Restore notices once the connection they were offered on is gone: on another
    /// device, Restore would set that machine's work offset.
    fn follow(&mut self, cx: &mut Cx) -> bool {
        let Some(offered) = &self.offer else { return false };
        if cx.state.machine.snapshot.connection.id.as_ref() == Some(offered) {
            return false;
        }
        self.offer = None;
        cx.state.notices.retain(|notice| !is_restore(notice));
        true
    }
}

/// Whether `notice` is an interactive run's Restore.
pub(super) fn is_restore(notice: &Notice) -> bool {
    let sets_work_offset = matches!(
        notice.action,
        Some(Command::Machine(MachineCmd::Command(MachineCommand::SetWorkOffset { .. })))
    );
    sets_work_offset && notice.action_label.as_deref() == Some("Restore")
}

/// Where the probe's tip is in `setup`'s table coordinates, as the 3D view draws the tool: its
/// machine position on the table, which is fixed to the machine (`SetupOutline::machine_table`),
/// whatever the work offset is; None until the setup's table is known on the machine.
pub(super) fn probe_on_table(state: &AppState, plate: &SetupId) -> Option<[f64; 3]> {
    let machine = state.machine.snapshot.telemetry.as_ref()?.machine?;
    state
        .workspace
        .outline
        .setup(plate)?
        .assembly
        .machine_table?
        .from_machine([machine.x, machine.y, machine.z])
}

/// The machine's work offset (the active work coordinate system's, normally G54), machine
/// coordinates.
pub(super) fn work_offset(snapshot: &MachineSnapshot) -> Option<[f64; 3]> {
    let origin = snapshot.telemetry.as_ref()?.work_origin?;
    Some([origin.x, origin.y, origin.z])
}

/// Whether two work offsets are the same, as the connected machine's firmware compares them (its
/// machine definition's `work_offset_tolerance`); exactly, for a machine no machine definition has.
pub(super) fn same_work_offset(state: &AppState, a: [f64; 3], b: [f64; 3]) -> bool {
    let tolerance = state.connected_definition().map_or(0.0, |kit| kit.work_offset_tolerance);
    (0..3).all(|axis| (a[axis] - b[axis]).abs() <= tolerance)
}

/// What a run of the subject is named after: its operation, or the strategy as Probing offers it.
pub(super) fn subject_name(plate: Option<&SetupOutline>, subject: &FlowSubject) -> String {
    match subject {
        FlowSubject::Operation { operation, .. } => plate
            .and_then(|plate| plate.operations.iter().find(|item| item.id == *operation))
            .map_or_else(|| operation.to_string(), |item| item.name.clone()),
        FlowSubject::Strategy { strategy, .. } => plate
            .and_then(|plate| plate.probing.strategies.iter().find(|offer| offer.id == *strategy))
            .map_or_else(|| strategy.label().to_owned(), |offer| offer.name.clone()),
    }
}

/// Why a job of the run ended without its result.
pub(super) fn job_error(job: &JobState, phase: JobPhase) -> Reason {
    let reported = job.error.clone().or_else(|| job.faults.last().map(|fault| fault.message.clone()));
    let said = match phase {
        JobPhase::Stopped => return FlowReason::Stopped.into(),
        JobPhase::Lost => FlowReason::JobLost,
        JobPhase::Unverified => FlowReason::EndUnchecked,
        _ => FlowReason::Failed,
    };
    reported.map_or_else(|| said.into(), Reason::from)
}

pub(super) fn alarm(snapshot: &MachineSnapshot) -> Reason {
    let code = snapshot.telemetry.as_ref().and_then(|telemetry| telemetry.alarm_code());
    MachineReason::Alarm { code: code.map(|code| code.to_string()) }.into()
}
