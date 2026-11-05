//! Commands, probe touches, console lines and the simulator's bed, each one operation; and Stop,
//! which preempts everything.

use std::rc::Rc;
use std::sync::Arc;

use openspindle_machine_contract::command_rules::{AdmissionRequest, Operation};
use openspindle_machine_contract::commands::{MachineCommand, ProbeContact};
use openspindle_machine_contract::simulator::{SimulatedBed, is_simulator};
use openspindle_machine_contract::snapshot::{ActivityKind, MachineSnapshot};

use crate::core::abort::AbortSignal;
use crate::core::errors::{MachineError, MachineErrorCode, MachineResult, refused};
use crate::core::operations::command::execute_command;
use crate::core::operations::console::send_console_line;
use crate::core::telemetry_store::StatusWait;
use crate::firmware::adapter::Line;
use crate::sim::simulated_bed_line;

use super::MachineController;
use super::reads::ReadKind;

const STOP_CONFIRM_MS: f64 = 8000.0;

impl MachineController {
    pub async fn execute(
        self: &Rc<Self>,
        command: MachineCommand,
        signal: Option<AbortSignal>,
    ) -> MachineResult<Arc<MachineSnapshot>> {
        command.validate().map_err(|invalid| MachineError::new(MachineErrorCode::Invalid, invalid.0))?;
        self.admit_now(AdmissionRequest::Command(&command))?;
        let connection_id = self.state.borrow().link.as_ref().map(|link| link.connection_id.clone());
        match &command {
            MachineCommand::LightOffWhenIdle { connection_id: id } if connection_id.as_ref() != Some(id) => {
                return Err(refused(
                    "The machine connection changed. No automatic work light off command was sent.",
                ));
            }
            _ => {}
        }
        if matches!(command, MachineCommand::Pause) {
            let tracker = self.tracker();
            if let Some(tracker) = tracker {
                tracker.borrow_mut().pause_requested();
            }
        }
        let preflight =
            if matches!(command, MachineCommand::LightOffWhenIdle { .. }) { signal } else { None };
        let label = command.kind().label();
        self.operate(ActivityKind::Command, label, move |context| async move {
            execute_command(&context, &command, preflight.as_ref()).await
        })
        .await?;
        Ok(self.snapshot())
    }

    /// One probe touch (`MachineCommand::ProbeTouch`), sent and proved as any command is, and
    /// the contact the machine reported for it: its last, the search's own. Without one the
    /// touch's outcome is unknown. Stop aborts it as any command; nothing is retried.
    pub async fn probe_touch(self: &Rc<Self>, command: MachineCommand) -> MachineResult<ProbeContact> {
        if !matches!(command, MachineCommand::ProbeTouch { .. }) {
            return Err(MachineError::new(MachineErrorCode::Invalid, "Not a probe touch."));
        }
        self.state.borrow_mut().probe_contacts = Some(Vec::new());
        let result = self.execute(command, None).await;
        let contacts = self.state.borrow_mut().probe_contacts.take().unwrap_or_default();
        result?;
        contacts.last().copied().ok_or_else(|| {
            MachineError::new(
                MachineErrorCode::Unverified,
                "The machine reported no contact for the probe touch. Check the machine.",
            )
        })
    }

    /// A contact reported while a probe touch runs, kept for it.
    pub(super) fn on_probe_line(&self, link: u64, line: &Line) {
        if !self.is_current(link) {
            return;
        }
        let mut state = self.state.borrow_mut();
        let Some(contacts) = state.probe_contacts.as_mut() else { return };
        if let Some(contact) = self.adapter.probe_contact(&line.text) {
            contacts.push(contact);
        }
    }

    /// Sends a line typed in the console, admitted like any command; the console shows the
    /// reply.
    pub async fn send_console_line(self: &Rc<Self>, line: &str) -> MachineResult<Arc<MachineSnapshot>> {
        let line = openspindle_machine_contract::console::validate_console_line(line)
            .map_err(|invalid| MachineError::new(MachineErrorCode::Invalid, invalid.0))?;
        self.admit_now(AdmissionRequest::Operation(Operation::Console))?;
        self.operate(ActivityKind::Command, "Console command", move |context| async move {
            send_console_line(&context, &line).await
        })
        .await?;
        Ok(self.snapshot())
    }

    /// Tells the simulator what the setup positions on its bed, as a console line while idle; a
    /// machine is never sent one.
    pub async fn simulate_bed(self: &Rc<Self>, bed: SimulatedBed) -> MachineResult<Arc<MachineSnapshot>> {
        if !bed.is_valid() {
            return Err(MachineError::new(MachineErrorCode::Invalid, "Invalid simulated bed."));
        }
        let simulator = self
            .session()
            .and_then(|session| session.device())
            .is_some_and(|device| is_simulator(&device.host));
        if !simulator {
            return Err(refused("Only the simulator takes a bed."));
        }
        self.admit_now(AdmissionRequest::Operation(Operation::Console))?;
        let line = simulated_bed_line(&bed);
        self.operate(ActivityKind::Command, "Simulated bed", move |context| async move {
            send_console_line(&context, &line).await
        })
        .await?;
        Ok(self.snapshot())
    }

    /// Preempts everything: transfer cancel, operations, deferred reads, then the halt.
    pub async fn stop(self: &Rc<Self>) -> MachineResult<Arc<MachineSnapshot>> {
        let Some(session) = self.ready_session() else {
            return Err(MachineError::new(MachineErrorCode::NotConnected, "Connect a machine first."));
        };
        let transfer = self.state.borrow().transfer.clone();
        if let Some(cancel) = transfer {
            for frame in cancel() {
                let _ = session.send(&frame);
            }
        }
        let aborted = self.state.borrow().activity.as_ref().map(|activity| activity.controller.clone());
        if let Some(controller) = aborted {
            controller.abort(MachineError::new(MachineErrorCode::Cancelled, "Interrupted by Stop."));
        }
        let deferred = std::mem::take(&mut self.state.borrow_mut().deferred);
        for entry in deferred {
            self.reject_read(
                ReadKind::of(entry.kind),
                MachineError::new(MachineErrorCode::Cancelled, "Cancelled by Stop."),
            );
        }
        let tracker = self.tracker();
        if let Some(tracker) = tracker {
            tracker.borrow_mut().stop_requested();
        }
        self.trace.trace_note("Stop requested");
        let after = session.store.sequence();
        let adapter = self.adapter;
        session.send_quiet(&adapter.halt())?;
        let activity = self.begin(ActivityKind::Stop, "Stop");
        let boost = session.boost_polling();
        session.request_status(true);
        let confirmed = session
            .store
            .wait_for(
                move |telemetry| adapter.halted(telemetry),
                StatusWait::new(STOP_CONFIRM_MS, "The machine did not confirm Stop.", &AbortSignal::never())
                    .after(after),
            )
            .await;
        drop(boost);
        let result = match confirmed {
            Ok(_) => {
                self.state.borrow_mut().lockout = None;
                Ok(())
            }
            Err(error) if error.is(MachineErrorCode::Timeout) => {
                let lockout = "The machine did not confirm Stop. Check the machine; Stop remains available.";
                self.state.borrow_mut().lockout = Some(lockout.into());
                Err(MachineError::new(MachineErrorCode::Unverified, lockout))
            }
            Err(error) => Err(error),
        };
        self.end(activity);
        result?;
        Ok(self.snapshot())
    }
}
