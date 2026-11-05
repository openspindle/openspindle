//! The snapshot the controller publishes: built when it changed, sent once the work yields.

use std::sync::Arc;

use openspindle_machine_contract::snapshot::{Connection, ConnectionStatus, Lockout, MachineSnapshot};

use crate::core::admission::availability;

use super::MachineController;

impl MachineController {
    pub fn snapshot(&self) -> Arc<MachineSnapshot> {
        if !self.state.borrow().dirty {
            return self.state.borrow().current.clone();
        }
        let revision = self.state.borrow().current.revision + 1;
        let snapshot = Arc::new(self.build(revision));
        let mut state = self.state.borrow_mut();
        state.current = snapshot.clone();
        state.dirty = false;
        snapshot
    }

    /// Marks the snapshot changed; watchers get the new one once the current work yields, so a
    /// burst of changes is one snapshot.
    pub(super) fn publish(&self) {
        {
            let mut state = self.state.borrow_mut();
            state.dirty = true;
            if state.notify_queued {
                return;
            }
            state.notify_queued = true;
        }
        let controller = self.me.clone();
        tokio::task::spawn_local(async move {
            let Some(controller) = controller.upgrade() else { return };
            controller.state.borrow_mut().notify_queued = false;
            let snapshot = controller.snapshot();
            controller.snapshots.send_replace(snapshot);
        });
    }

    fn build(&self, revision: u64) -> MachineSnapshot {
        let session = self.session();
        let ready = session.as_ref().filter(|session| session.ready());
        let telemetry = ready.and_then(|session| session.telemetry());
        let status = match (ready, &session) {
            (Some(_), _) => ConnectionStatus::Connected,
            (None, Some(_)) => ConnectionStatus::Connecting,
            (None, None) => ConnectionStatus::Disconnected,
        };
        let features = ready.and_then(|session| session.identity()).map(|identity| {
            self.adapter
                .features(&identity, telemetry.as_ref())
                .with(self.adapter.anchors().is_some(), self.adapter.configuration().is_some())
        });
        let availability = self.with_admission(None, availability);
        let state = self.state.borrow();
        let link = state.link.as_ref().filter(|_| ready.is_some());
        MachineSnapshot {
            revision,
            connection: Connection {
                id: link.map(|link| link.connection_id.clone()),
                status,
                device: ready.and_then(|session| session.device()),
                // Failed attempts while the machine restarts or a job reconnects are expected, not
                // errors.
                error: match state.restart.is_some() || state.rejoin.is_some() {
                    true => None,
                    false => state.last_error.clone(),
                },
                restarting: state.restart.is_some(),
                reconnecting: state.rejoin.is_some(),
                restart_needed: link.is_some_and(|link| link.restart_needed),
            },
            features,
            telemetry,
            availability,
            activity: state.activity.as_ref().map(|activity| activity.activity.clone()),
            deferred: state.deferred.clone(),
            job: state.job.as_ref().map(|job| job.state().clone()),
            anchors: state.anchors.clone(),
            lockout: state.lockout.clone().map(|reason| Lockout { reason }),
            limits: ready.map(|_| *self.adapter.limits()),
            control_layout: ready.map(|_| self.adapter.control_layout()),
            tool_setter: ready.and(state.tool_setter),
        }
    }
}
