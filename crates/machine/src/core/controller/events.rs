//! What the session reports of a connection, as the controller takes it.

use std::cell::RefCell;
use std::rc::Weak;

use openspindle_machine_contract::command_rules::Identity;
use openspindle_machine_contract::snapshot::{ConnectTarget, ConnectedDevice};
use openspindle_machine_contract::telemetry::Telemetry;
use tokio::sync::oneshot;

use crate::core::errors::{MachineResult, connection_lost};
use crate::core::session::SessionEvents;
use crate::firmware::adapter::Line;

use super::MachineController;
use super::auto_reads::AFTER_STATUS;

/// The session's events for one connection, which the controller ignores once it is not the
/// current one.
pub(super) struct Events {
    controller: Weak<MachineController>,
    link: u64,
    target: ConnectTarget,
    identified: RefCell<Option<oneshot::Sender<MachineResult<()>>>>,
}

impl Events {
    /// `identified` settles once the device is verified, or fails as the connection closes first.
    pub(super) fn new(
        controller: Weak<MachineController>,
        link: u64,
        target: ConnectTarget,
        identified: oneshot::Sender<MachineResult<()>>,
    ) -> Self {
        Self { controller, link, target, identified: RefCell::new(Some(identified)) }
    }
}

impl SessionEvents for Events {
    fn identified(&self, _device: &ConnectedDevice, _identity: &Identity) {
        let Some(controller) = self.controller.upgrade() else { return };
        if controller.on_identified(self.link)
            && let Some(identified) = self.identified.borrow_mut().take()
        {
            let _ = identified.send(Ok(()));
        }
    }

    fn status(&self, telemetry: &Telemetry) {
        if let Some(controller) = self.controller.upgrade() {
            controller.on_status(self.link, telemetry);
        }
    }

    fn line(&self, line: &Line) {
        if let Some(controller) = self.controller.upgrade() {
            controller.on_probe_line(self.link, line);
            controller.on_line(self.link, line);
        }
    }

    fn tick(&self, now: f64) {
        if let Some(controller) = self.controller.upgrade() {
            controller.on_tick(self.link, now);
        }
    }

    fn closed(&self, error: Option<&str>) {
        if let Some(controller) = self.controller.upgrade() {
            controller.on_closed(self.link, error);
        }
        if let Some(identified) = self.identified.borrow_mut().take() {
            let message = error.map_or_else(
                || format!("Could not connect to {}:{}.", self.target.host, self.target.port),
                str::to_owned,
            );
            let _ = identified.send(Err(connection_lost(message)));
        }
    }
}

impl MachineController {
    /// A status: the job's tracker follows it first, then what follows on from it.
    fn on_status(&self, link: u64, telemetry: &Telemetry) {
        if !self.is_current(link) {
            return;
        }
        let tracker = self.tracker();
        if let Some(tracker) = tracker {
            let update = tracker.borrow_mut().status(telemetry);
            self.apply_tracker(update);
        }
        self.follow_on(&AFTER_STATUS, Some(telemetry));
        self.publish();
    }
}
