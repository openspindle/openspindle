//! An interactive run sent touch by touch (`FlowRunMode::Touches`): an inspection, whose every
//! touch is a probe touch of its own, so the machine reports each contact even where a played
//! file's would report nothing. Once the user presses Run on the flow's Run step, the domain's
//! `TouchRun` says which command goes next and keeps what each answer found; at its end the
//! workspace measures the contacts (`WorkspaceEngine::interactive_report`) for the flow's outcome.
//!
//! One command at a time, each the Run click's (the user's), checked against the machine's
//! availability and travel first, holding the in-flight gate for the whole run so nothing else
//! is sent meanwhile. Nothing retries: a refusal, a failure, a touch that found nothing, an
//! alarm, a lost connection or a Stop ends the run with its reason, and nothing is sent after a
//! Stop, Disconnect, Connect or Reset. It never sets or touches the work offset.

use openspindle_ports::{FlowReason, MachineCommand, MachineReason, MachineState, ProbeContact, TouchRun};

// The core's own types and imports (`Core`, `Event`, the ports and the state).
use super::*;
use crate::availability::command_in_run;
use crate::state::{FlowOutcome, FlowRun, Touching};

/// Why the touches' run did not start.
const NO_ORIGIN: FlowReason = FlowReason::NoAsker;
const NO_POSITION: MachineReason = MachineReason::PositionNotReported;
/// Why it ended on a Stop, Disconnect, Connect or Reset.
const STOPPED: FlowReason = FlowReason::Stopped;
/// What the run's task is called while it holds the in-flight gate.
const LABEL: &str = "Inspection";
/// How long the next step waits, once the one before was answered, for the machine's snapshot
/// to show it idle with nothing under way; then the machine's own answer decides.
const SETTLE: Duration = Duration::from_secs(5);

impl Core {
    /// Starts sending the flow's touches: from where the probe is now, under the Run click's
    /// origin, which must be the user's (an agent's Run is approved first, and then is).
    pub(super) fn flow_touch_start(&mut self) {
        let Some(flow) = &self.state.prepare.flow else { return };
        let FlowRun::Touches { touches, .. } = &flow.run else {
            return self.refuse_with(FlowReason::TouchesPreparing);
        };
        let touches = touches.clone();
        let Some(origin) = self.exec.as_ref().map(|exec| exec.origin.clone()) else {
            return self.refuse_with(NO_ORIGIN);
        };
        if !origin.is_user() {
            log::error!("Refused an inspection's touches for {origin:?}: only the user's Run sends them.");
            return self.refuse_with(FlowReason::OnlyUserSendsTouches);
        }
        let Some(at) = self.state.machine.snapshot.telemetry.as_ref().and_then(|t| t.machine) else {
            return self.refuse_with(NO_POSITION);
        };
        let (doc, draft) = (self.state.workspace.placed.clone(), flow.draft.clone());
        let task = self.new_task(LABEL);
        self.state.machine.in_flight = Some((task, LABEL));
        let touching = Touching {
            run: TouchRun::new((*touches).clone(), [at.x, at.y, at.z]),
            origin,
            task,
            doc,
            draft,
            stops: *super::machine::lock(&self.tasks.stops),
            sending: false,
            ended: None,
            answered: None,
        };
        if let Some(flow) = &mut self.state.prepare.flow {
            flow.run = FlowRun::Touching(Box::new(touching));
        }
        self.flow_touch_follow();
    }

    /// While the touches go: the next one sent once the one before is answered, or the run
    /// ended when one failed, was stopped, or the machine went into alarm or away. True when it
    /// changed what the flow shows.
    pub(super) fn flow_touch_follow(&mut self) -> bool {
        let Some(FlowRun::Touching(touching)) = self.state.prepare.flow.as_ref().map(|flow| &flow.run) else {
            return false;
        };
        let snapshot = &self.state.machine.snapshot;
        let stopped = *super::machine::lock(&self.tasks.stops) != touching.stops;
        // The step's future stopped without an answer (`Event::MachineStopped`): none comes.
        let task =
            self.state.tasks.iter().find(|record| record.id == touching.task).map(|record| &record.status);
        let lost = match task {
            Some(TaskStatus::Failed(reason) | TaskStatus::Unverified(reason)) => Some(reason.clone()),
            Some(TaskStatus::Cancelled) => Some(STOPPED.into()),
            Some(TaskStatus::Running | TaskStatus::Succeeded) | None => None,
        };
        if let Some(reason) = lost {
            self.flow_touch_end(Err(reason));
            return true;
        }
        let reason = match () {
            _ if touching.ended.is_some() => touching.ended.clone(),
            _ if stopped => Some(STOPPED.into()),
            _ if !snapshot.is_connected() => Some(MachineReason::ConnectionLostInRun.into()),
            _ if snapshot.telemetry.as_ref().is_some_and(|t| t.state == MachineState::Alarm) => {
                Some(alarm(snapshot))
            }
            _ => None,
        };
        if let Some(reason) = reason {
            // Its command's answer still comes; the run ends once it has.
            if touching.sending {
                if let Some(FlowRun::Touching(touching)) =
                    self.state.prepare.flow.as_mut().map(|flow| &mut flow.run)
                    && touching.ended.is_none()
                {
                    touching.ended = Some(reason);
                    return true;
                }
                return false;
            }
            self.flow_touch_end(Err(reason));
            return true;
        }
        if touching.sending {
            return false;
        }
        // The snapshot after an answer may still show its command under way: wait for it.
        let settled = snapshot.activity.is_none()
            && snapshot.telemetry.as_ref().is_some_and(|t| t.state == MachineState::Idle);
        let waited = touching.answered.is_some_and(|at| self.clock.now().duration_since(at) >= SETTLE);
        if !settled && !waited {
            return false;
        }
        let at = snapshot.telemetry.as_ref().and_then(|t| t.machine).map(|at| [at.x, at.y, at.z]);
        let command = match touching.run.next(at) {
            Ok(Some(command)) => command,
            Ok(None) => {
                let measured = self.flow_touch_report();
                self.flow_touch_end(measured);
                return true;
            }
            Err(reason) => {
                self.flow_touch_end(Err(reason.into()));
                return true;
            }
        };
        let allowed = command_in_run(&self.state, &command);
        if !allowed.allowed {
            let reason = allowed.reason.unwrap_or_else(|| MachineReason::NotAvailable.into());
            self.flow_touch_end(Err(reason));
            return true;
        }
        self.flow_touch_send(command);
        true
    }

    /// Sends the step's command, unless a Stop came since the run started; its answer comes
    /// back to `flow_touched`.
    fn flow_touch_send(&mut self, command: MachineCommand) {
        let Some(flow) = &mut self.state.prepare.flow else { return };
        let id = flow.id;
        let FlowRun::Touching(touching) = &mut flow.run else { return };
        touching.sending = true;
        let (task, stops_then) = (touching.task, touching.stops);
        log::info!("Interactive inspection: {}", command.kind().label());
        let machine = self.services.machine.clone();
        let inbox = self.inbox.clone();
        let stops = self.tasks.stops.clone();
        self.spawn_machine(task, async move {
            let touch = matches!(command, MachineCommand::ProbeTouch { .. });
            // Handed over under the Stop count: a Stop counted first, and it never goes.
            let (touched, moved) = {
                let guard = super::machine::lock(&stops);
                match (*guard == stops_then, touch) {
                    (false, _) => (None, None),
                    (true, true) => (Some(machine.probe_touch(command)), None),
                    (true, false) => (None, Some(machine.command(command))),
                }
            };
            let result = match (touched, moved) {
                (Some(touched), _) => touched.await.map(Some),
                (None, Some(moved)) => moved.await.map(|()| None),
                (None, None) => Err(MachineError::Cancelled),
            };
            inbox.post(Event::Done(Box::new(move |core| core.flow_touched(id, result)))).await;
        });
    }

    /// A step's answer: its contact kept and the next step chosen, or the run ending with why
    /// it failed. Dropped when the flow is another one by now.
    fn flow_touched(&mut self, id: u64, result: Result<Option<ProbeContact>, MachineError>) {
        let Some(flow) = &mut self.state.prepare.flow else { return };
        if flow.id != id {
            return;
        }
        let FlowRun::Touching(touching) = &mut flow.run else { return };
        touching.sending = false;
        touching.answered = Some(self.clock.now());
        match result {
            Err(MachineError::Cancelled) => touching.ended = touching.ended.take().or(Some(STOPPED.into())),
            Err(error) => touching.ended = touching.ended.take().or(Some(error.to_string().into())),
            Ok(contact) => {
                if let Err(reason) = touching.run.answered(contact) {
                    touching.ended = Some(reason.into());
                }
            }
        }
        // The next step goes from the pump's follow, once the snapshot shows the answer.
    }

    /// What the contacts measure, by the document and draft the run was made with.
    fn flow_touch_report(&self) -> Result<FlowOutcome, Reason> {
        let Some(flow) = &self.state.prepare.flow else { return Err(FlowReason::NoRunOpen.into()) };
        let FlowRun::Touching(touching) = &flow.run else { return Err(FlowReason::Ended.into()) };
        let report = self.services.workspace.interactive_report(
            &touching.doc,
            &flow.subject,
            &touching.draft,
            touching.run.contacts(),
        );
        match report {
            Some(report) => {
                Ok(FlowOutcome { work_offset: None, restored: None, inspection: Some(report), planned: None })
            }
            None => Err(FlowReason::ContactsFitNothing.into()),
        }
    }

    /// The run ended: its task answered, the in-flight gate open again, and the flow done.
    fn flow_touch_end(&mut self, ended: Result<FlowOutcome, Reason>) {
        let Some(flow) = &mut self.state.prepare.flow else { return };
        let FlowRun::Touching(touching) = &flow.run else { return };
        let task = touching.task;
        if let Err(reason) = &ended {
            log::warn!("Interactive inspection ended: {reason:?}");
        }
        flow.run = FlowRun::Done(ended.clone());
        if self.state.machine.in_flight.is_some_and(|(running, _)| running == task) {
            self.state.machine.in_flight = None;
        }
        let running =
            self.state.tasks.iter().any(|record| record.id == task && record.status == TaskStatus::Running);
        if running {
            self.finish_task(
                task,
                match ended {
                    Ok(_) => TaskStatus::Succeeded,
                    Err(Reason::Flow(FlowReason::Stopped)) => TaskStatus::Cancelled,
                    Err(reason) => TaskStatus::Failed(reason),
                },
            );
        }
    }
}

fn alarm(snapshot: &MachineSnapshot) -> Reason {
    let code = snapshot.telemetry.as_ref().and_then(|telemetry| telemetry.alarm_code());
    MachineReason::Alarm { code: code.map(|code| code.to_string()) }.into()
}
