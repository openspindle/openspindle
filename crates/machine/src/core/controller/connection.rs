//! Connecting to a device, disconnecting, and resetting the machine, which reconnects.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use openspindle_machine_contract::command_rules::{AdmissionRequest, Operation};
use openspindle_machine_contract::job::JobPhase;
use openspindle_machine_contract::snapshot::{
    AnchorsState, ConnectRequest, ConnectTarget, DisconnectRequest, MachineSnapshot, NetworkDevice,
};
use tokio::sync::oneshot;

use crate::core::errors::{MachineError, MachineErrorCode, MachineResult, connection_lost};
use crate::core::job_execution::JobExecution;
use crate::core::ports::sleep_ms;
use crate::core::session::MachineSession;

use super::auto_reads::AutoReads;
use super::events::Events;
use super::reads::ReadKind;
use super::{Link, MachineController, Rejoin};

/// Reset: the frame leaves before the session closes; the firmware reboots 3 s after it.
const RESET_SEND_MS: f64 = 300.0;
const RESET_FIRST_ATTEMPT_MS: f64 = 5000.0;
const RESET_RETRY_MS: f64 = 3000.0;
const RESET_GIVE_UP_MS: f64 = 90_000.0;
/// How long after a try connecting to a dropped job's machine is tried again.
const REJOIN_RETRY_MS: f64 = 3000.0;

/// Why leaving a running job waits for the user's confirmation, in the quit prompt's words.
#[derive(Clone, Copy)]
enum Leaving {
    Disconnect,
    Connect,
}

impl Leaving {
    fn reason(self) -> &'static str {
        match self {
            Self::Disconnect => {
                "A job is running on the machine. Disconnecting ends OpenSpindle's tracking of the job, but the machine keeps running the program. Use Stop first to end it."
            }
            Self::Connect => {
                "A job is running on the machine. Connecting to another machine disconnects OpenSpindle from it, but the machine keeps running the program. Use Stop first to end it."
            }
        }
    }
}

impl MachineController {
    pub async fn discover(&self) -> MachineResult<Vec<NetworkDevice>> {
        self.discovery.discover().await
    }

    /// Connects to a device. A device's identity (device profile, height maps) is its model and
    /// announced name, so a target given only by address takes the name the device announces
    /// over the LAN; only a device that never announces is named by its address. While a job
    /// runs, connecting to another device takes the user's confirmation. Disconnecting while
    /// the name is looked up (up to 3 s) cancels the connect.
    pub async fn connect(self: &Rc<Self>, request: ConnectRequest) -> MachineResult<Arc<MachineSnapshot>> {
        request.validate().map_err(|invalid| MachineError::new(MachineErrorCode::Invalid, invalid.0))?;
        let confirmed = request.confirmed.unwrap_or(false);
        let target = request.target();
        if !self.connected_to(&target) {
            self.confirm_leaving_job(confirmed, Leaving::Connect)?;
        }
        self.end_restart();
        if self.rejoins_another(&target) {
            self.end_rejoin();
            if let Some(session) = self.session() {
                session.close(None);
            }
        }
        if target.name.is_some() {
            return self.open(target, confirmed).await;
        }
        let disconnects = self.state.borrow().disconnects;
        let name = self.discovery.name_of(&target).await;
        if disconnects != self.state.borrow().disconnects {
            return Err(MachineError::new(
                MachineErrorCode::Cancelled,
                "Disconnected before the machine was connected.",
            ));
        }
        let target = match name {
            Some(name) => ConnectTarget { name: Some(name), ..target },
            None => target,
        };
        self.open(target, confirmed).await
    }

    async fn open(
        self: &Rc<Self>,
        target: ConnectTarget,
        confirmed: bool,
    ) -> MachineResult<Arc<MachineSnapshot>> {
        if self.connected_to(&target) {
            return Ok(self.snapshot());
        }
        let existing = self.session();
        if existing.as_ref().is_some_and(|session| !session.ready()) {
            return Err(MachineError::new(
                MachineErrorCode::Busy,
                "A machine connection is already in progress.",
            ));
        }
        // Checked again: a job may have started while the device's name was looked up.
        self.confirm_leaving_job(confirmed, Leaving::Connect)?;
        if let Some(existing) = existing {
            existing.close(None);
        }
        let (identified, opened) = oneshot::channel();
        let id = {
            let mut state = self.state.borrow_mut();
            state.next_link += 1;
            state.next_link
        };
        let events = Rc::new(Events::new(self.me.clone(), id, target.clone(), identified));
        let session =
            MachineSession::connect(self.adapter, self.clock.clone(), target, events, self.trace.clone());
        {
            let mut state = self.state.borrow_mut();
            state.link = Some(Link {
                id,
                session,
                connection_id: uuid::Uuid::new_v4().to_string(),
                restart_needed: false,
            });
            state.last_error = None;
        }
        self.publish();
        opened.await.unwrap_or_else(|_| Err(connection_lost("The machine was disconnected.")))?;
        Ok(self.snapshot())
    }

    /// Ends the connection, and any connect still looking up its device's name; leaving a
    /// running job takes the user's confirmation.
    pub fn disconnect(&self, request: DisconnectRequest) -> MachineResult<Arc<MachineSnapshot>> {
        self.confirm_leaving_job(request.confirmed.unwrap_or(false), Leaving::Disconnect)?;
        self.state.borrow_mut().disconnects += 1;
        self.end_restart();
        self.end_rejoin();
        if let Some(session) = self.session() {
            session.close(None);
        }
        self.state.borrow_mut().last_error = None;
        self.publish();
        Ok(self.snapshot())
    }

    /// Whether the connection is with the device at this address.
    fn connected_to(&self, target: &ConnectTarget) -> bool {
        self.ready_session()
            .and_then(|session| session.device())
            .is_some_and(|device| device.host == target.host && device.port == target.port)
    }

    /// Closing the session a job runs on never stops its program, and the app's Stop goes with
    /// it, as when quitting: the request must say the user confirmed it.
    fn confirm_leaving_job(&self, confirmed: bool, request: Leaving) -> MachineResult<()> {
        let state = self.state.borrow();
        let active = state.job.as_ref().is_some_and(JobExecution::active);
        if confirmed || state.link.is_none() || !active {
            return Ok(());
        }
        Err(MachineError::new(MachineErrorCode::ConfirmationRequired, request.reason()))
    }

    /// Restarts the controller. `reset` reboots it a few seconds later and the connection does
    /// not survive that, so the session ends here and the same device is connected again once
    /// it answers. Never under a running program or an operation.
    pub async fn reset(self: &Rc<Self>) -> MachineResult<Arc<MachineSnapshot>> {
        let session = self.session();
        let device = session.as_ref().filter(|session| session.ready()).and_then(|session| session.device());
        let (Some(session), Some(device)) = (session, device) else {
            return Err(MachineError::new(MachineErrorCode::NotConnected, "Connect a machine first."));
        };
        self.admit_now(AdmissionRequest::Operation(Operation::Reset))?;
        self.trace.trace_note("Reset requested");
        session.send(&self.adapter.restart())?;
        let restart = Rc::new(Cell::new(false));
        self.state.borrow_mut().restart = Some(restart.clone());
        self.publish();
        sleep_ms(RESET_SEND_MS).await;
        session.close(Some("The machine is restarting."));
        let controller = self.clone();
        let target = ConnectTarget { host: device.host, port: device.port, name: Some(device.name) };
        tokio::task::spawn_local(async move { controller.reconnect_after_reset(target, restart).await });
        Ok(self.snapshot())
    }

    async fn reconnect_after_reset(self: Rc<Self>, target: ConnectTarget, cancelled: Rc<Cell<bool>>) {
        let give_up_at = self.now() + RESET_GIVE_UP_MS;
        sleep_ms(RESET_FIRST_ATTEMPT_MS).await;
        while !cancelled.get() && self.now() < give_up_at {
            if self.open(target.clone(), false).await.is_ok() {
                break;
            }
            sleep_ms(RESET_RETRY_MS).await;
        }
        if cancelled.get() {
            return;
        }
        let ready = self.ready_session().is_some();
        {
            let mut state = self.state.borrow_mut();
            state.restart = None;
            if !ready {
                state.last_error = Some(
                    "The machine did not come back after the reset. Connect again once it is on.".into(),
                );
            }
        }
        self.publish();
    }

    /// Connects to `target` again and again for the job the dropped connection left playing
    /// there: connecting moves nothing, and the job's tracker takes it up from the first status.
    fn rejoin(&self, target: ConnectTarget) {
        let Some(controller) = self.rc() else { return };
        let cancelled = Rc::new(Cell::new(false));
        self.state.borrow_mut().rejoin =
            Some(Rejoin { target: target.clone(), cancelled: cancelled.clone() });
        tokio::task::spawn_local(async move { controller.rejoin_job(target, cancelled).await });
    }

    async fn rejoin_job(self: Rc<Self>, target: ConnectTarget, cancelled: Rc<Cell<bool>>) {
        while !cancelled.get() {
            sleep_ms(REJOIN_RETRY_MS).await;
            if cancelled.get() {
                return;
            }
            if self.open(target.clone(), false).await.is_ok() {
                break;
            }
        }
        if cancelled.get() {
            return;
        }
        log::info!("Connected to {} again", target.host);
        self.state.borrow_mut().rejoin = None;
        self.publish();
    }

    /// A dropped job waits for another machine than `target`.
    fn rejoins_another(&self, target: &ConnectTarget) -> bool {
        let state = self.state.borrow();
        let rejoin = state.rejoin.as_ref();
        rejoin.is_some_and(|rejoin| rejoin.target.host != target.host || rejoin.target.port != target.port)
    }

    /// Gives up on a dropped job: nothing connects for it any more, and it ends as lost.
    pub(super) fn end_rejoin(&self) {
        let Some(rejoin) = self.state.borrow_mut().rejoin.take() else { return };
        rejoin.cancelled.set(true);
        if let Some(tracker) = self.tracker() {
            let update = tracker.borrow_mut().abandoned();
            self.apply_tracker(update);
        }
    }

    fn end_restart(&self) {
        if let Some(restart) = self.state.borrow_mut().restart.take() {
            restart.set(true);
        }
    }

    pub(super) fn mark_restart_needed(&self, session: &Rc<MachineSession>) {
        if let Some(link) = self.state.borrow_mut().link.as_mut()
            && Rc::ptr_eq(&link.session, session)
        {
            link.restart_needed = true;
        }
    }

    pub(super) fn connection_id(&self) -> Option<String> {
        self.state.borrow().link.as_ref().map(|link| link.connection_id.clone())
    }

    pub(super) fn on_identified(&self, link: u64) -> bool {
        if !self.is_current(link) {
            return false;
        }
        {
            let mut state = self.state.borrow_mut();
            state.last_error = None;
            state.lockout = None;
            state.auto_reads = AutoReads::default();
            state.anchors = AnchorsState { value: None, reading: false, error: None };
            state.tool_setter = None;
        }
        self.publish();
        true
    }

    pub(super) fn on_closed(&self, link: u64, error: Option<&str>) {
        if !self.is_current(link) {
            return;
        }
        let (device, tracker, activity, deferred) = {
            let mut state = self.state.borrow_mut();
            let device = state.link.take().and_then(|link| link.session.device());
            state.last_error = error.map(str::to_owned);
            state.lockout = None;
            state.transfer = None;
            (
                device,
                state.job.as_ref().and_then(JobExecution::tracker).cloned(),
                state.activity.as_ref().map(|activity| activity.controller.clone()),
                std::mem::take(&mut state.deferred),
            )
        };
        if let (Some(device), Some(error)) = (&device, error) {
            log::warn!("The connection to {} closed: {error}", device.host);
        }
        let mut dropped_job = false;
        if let Some(tracker) = tracker {
            // Closed by the app, nothing follows the job; dropped, it plays on.
            let update = match error {
                Some(_) => tracker.borrow_mut().disconnected(),
                None => tracker.borrow_mut().abandoned(),
            };
            dropped_job = update.phase == JobPhase::Reconnecting;
            self.apply_tracker(update);
        }
        let lost = connection_lost(error.unwrap_or("The machine was disconnected."));
        if let Some(activity) = activity {
            activity.abort(lost.clone());
        }
        for entry in deferred {
            self.reject_read(ReadKind::of(entry.kind), lost.clone());
        }
        self.state.borrow_mut().anchors.reading = false;
        if let Some(device) = device.filter(|_| dropped_job && self.state.borrow().rejoin.is_none()) {
            self.rejoin(ConnectTarget { host: device.host, port: device.port, name: Some(device.name) });
        }
        self.publish();
    }
}
