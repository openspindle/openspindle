//! Admission, and the one operation at a time: what takes the machine, what gives it back, and
//! what follows on once it is free.

use std::future::Future;
use std::rc::Rc;

use openspindle_machine_contract::command_rules::{
    Admission, AdmissionContext, AdmissionRequest, Identity, StateCheck,
};
use openspindle_machine_contract::snapshot::{Activity, ActivityKind};
use openspindle_machine_contract::telemetry::Telemetry;

use crate::core::abort::{AbortController, AbortSignal};
use crate::core::admission::admit;
use crate::core::errors::{MachineError, MachineErrorCode, MachineResult};
use crate::core::job_execution::JobExecution;
use crate::core::operations::context::OperationContext;

use super::auto_reads::AFTER_OPERATION;
use super::{Foreground, MachineController};

impl MachineController {
    /// A program streams while our job is active or the player reports progress. A halted
    /// controller has always aborted its player: a position it reports then is no stream.
    pub(super) fn streaming(&self, telemetry: Option<&Telemetry>) -> bool {
        let tracked = self
            .state
            .borrow()
            .job
            .as_ref()
            .and_then(JobExecution::tracker)
            .is_some_and(|tracker| tracker.borrow().streaming());
        tracked
            || telemetry.is_some_and(|telemetry| telemetry.job.is_some() && !self.adapter.halted(telemetry))
    }

    /// Runs `decide` with the machine's state as admission reads it: as the controller holds
    /// it, or as an operation sees it (`operation`: fresh telemetry, ignoring its own activity).
    pub(super) fn with_admission<R>(
        &self,
        operation: Option<&Telemetry>,
        decide: impl FnOnce(&AdmissionContext<'_>) -> R,
    ) -> R {
        let session = self.ready_session();
        let identity: Option<Identity> = session.as_ref().and_then(|session| session.identity());
        let held = session.as_ref().and_then(|session| session.telemetry());
        let telemetry = operation.or(held.as_ref());
        let streaming = self.streaming(telemetry);
        let state = self.state.borrow();
        let activity = if operation.is_some() {
            None
        } else {
            state.activity.as_ref().map(|activity| &activity.activity)
        };
        let anchors = self.adapter.anchors();
        let configuration = self.adapter.configuration();
        let switches = self.adapter.switches();
        let anchors_admit = anchors.map(|anchors| move |telemetry: &Telemetry| anchors.admit(telemetry));
        let write_admit = anchors
            .filter(|anchors| anchors.write().is_some())
            .map(|anchors| move |telemetry: &Telemetry| anchors.admit(telemetry));
        let read_configuration = configuration
            .map(|configuration| move |telemetry: &Telemetry| configuration.read_admit(telemetry));
        let write_configuration = configuration
            .map(|configuration| move |telemetry: &Telemetry| configuration.write_admit(telemetry));
        let read_switches = switches.map(|switches| move |telemetry: &Telemetry| switches.admit(telemetry));
        let context = AdmissionContext {
            connected: session.is_some(),
            identity: identity.as_ref(),
            telemetry,
            now: self.now(),
            activity,
            lockout: state.lockout.as_deref(),
            streaming,
            job: state.job.as_ref().map(JobExecution::state),
            rules: self.adapter.rules(),
            read_anchors: anchors_admit.as_ref().map(|check| check as StateCheck<'_>),
            write_anchors: write_admit.as_ref().map(|check| check as StateCheck<'_>),
            read_configuration: read_configuration.as_ref().map(|check| check as StateCheck<'_>),
            write_configuration: write_configuration.as_ref().map(|check| check as StateCheck<'_>),
            read_switches: read_switches.as_ref().map(|check| check as StateCheck<'_>),
            limits: self.adapter.limits(),
        };
        decide(&context)
    }

    /// Fails for a refusal; otherwise whether the request runs now (Allow) or waits (Defer).
    pub(super) fn admit_now(&self, request: AdmissionRequest<'_>) -> MachineResult<Admission> {
        self.with_admission(None, |context| match admit(request, context) {
            Admission::Refuse(reason) => {
                let code = if !context.connected {
                    MachineErrorCode::NotConnected
                } else if context.activity.is_some() {
                    MachineErrorCode::Busy
                } else {
                    MachineErrorCode::Refused
                };
                Err(MachineError::new(code, reason))
            }
            admission => Ok(admission),
        })
    }

    pub(super) fn begin(&self, kind: ActivityKind, label: &str) -> u64 {
        let id = {
            let mut state = self.state.borrow_mut();
            state.next_activity += 1;
            let id = state.next_activity;
            state.activity = Some(Foreground {
                id,
                activity: Activity { kind, label: label.to_owned(), started_at: (self.clock)() },
                controller: AbortController::new(),
            });
            id
        };
        self.publish();
        id
    }

    pub(super) fn end(&self, id: u64) {
        {
            let mut state = self.state.borrow_mut();
            if state.activity.as_ref().is_some_and(|activity| activity.id == id) {
                state.activity = None;
            }
        }
        self.publish();
        self.follow_on(&AFTER_OPERATION, None);
    }

    pub(super) async fn operate<T, F, Fut>(
        self: &Rc<Self>,
        kind: ActivityKind,
        label: &str,
        work: F,
    ) -> MachineResult<T>
    where
        F: FnOnce(OperationContext) -> Fut,
        Fut: Future<Output = MachineResult<T>>,
    {
        let (id, context) = self.begin_operation(kind, label)?;
        let result = work(context).await;
        self.end(id);
        result
    }

    /// Takes the machine for an operation now, so the next snapshot shows it as the activity
    /// even when its work starts later; `end` with the id it returns gives the machine back.
    pub(super) fn begin_operation(
        self: &Rc<Self>,
        kind: ActivityKind,
        label: &str,
    ) -> MachineResult<(u64, OperationContext)> {
        let Some(session) = self.ready_session() else {
            return Err(MachineError::new(MachineErrorCode::NotConnected, "Connect a machine first."));
        };
        let id = self.begin(kind, label);
        let signal = self
            .state
            .borrow()
            .activity
            .as_ref()
            .map_or_else(AbortSignal::never, |activity| activity.controller.signal());
        let streaming = {
            let controller = self.me.clone();
            let session = session.clone();
            Rc::new(move || {
                controller
                    .upgrade()
                    .is_some_and(|controller| controller.streaming(session.telemetry().as_ref()))
            })
        };
        let admit_fresh = {
            let controller = self.me.clone();
            Rc::new(move |request: AdmissionRequest<'_>, telemetry: &Telemetry| match controller.upgrade() {
                Some(controller) => {
                    controller.with_admission(Some(telemetry), |context| admit(request, context))
                }
                None => Admission::Refuse("Connect a machine first.".into()),
            })
        };
        let context = OperationContext {
            session,
            adapter: self.adapter,
            clock: self.clock.clone(),
            signal,
            streaming,
            admit: admit_fresh,
        };
        Ok((id, context))
    }
}
