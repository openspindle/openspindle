//! What an operation may use; it owns the machine until it settles.

use std::future::Future;
use std::rc::Rc;

use openspindle_machine_contract::command_rules::{Admission, AdmissionRequest};
use openspindle_machine_contract::telemetry::Telemetry;

use crate::firmware::adapter::{FirmwareAdapter, LineKind, excerpt};

use super::super::abort::AbortSignal;
use super::super::errors::{MachineError, MachineErrorCode, MachineResult, refused, rejected, timeout};
use super::super::ports::Clock;
use super::super::session::{MachineSession, ReplyEvent, ReplyOptions, ReplyVerdict};
use super::super::telemetry_store::StatusWait;

pub const PREFLIGHT_MS: f64 = 3000.0;
const AUTOMATIC_READY_MS: f64 = 30_000.0;
const IDENTITY_PROBE_MS: f64 = 1000.0;

/// Admission against fresh telemetry, ignoring the operation's own activity.
pub type Admit = Rc<dyn Fn(AdmissionRequest<'_>, &Telemetry) -> Admission>;

#[derive(Clone)]
pub struct OperationContext {
    pub session: Rc<MachineSession>,
    pub adapter: &'static dyn FirmwareAdapter,
    pub clock: Clock,
    pub signal: AbortSignal,
    /// A program stream exists (acknowledgements are not ours).
    pub streaming: Rc<dyn Fn() -> bool>,
    pub admit: Admit,
}

impl OperationContext {
    pub fn now(&self) -> f64 {
        (self.clock)()
    }

    pub fn streaming(&self) -> bool {
        (self.streaming)()
    }

    /// The same context, aborted also by `signal`.
    pub fn with_signal(&self, signal: &AbortSignal) -> Self {
        Self { signal: self.signal.any(signal), ..self.clone() }
    }
}

/// A status newer than now; nothing is sent to the machine before it arrives.
pub fn fresh_status(
    context: &OperationContext,
    timeout_message: &str,
) -> impl Future<Output = MachineResult<Telemetry>> + use<> {
    let session = &context.session;
    let after = session.store.sequence();
    session.request_status(true);
    session
        .store
        .wait_for(|_| true, StatusWait::new(PREFLIGHT_MS, timeout_message, &context.signal).after(after))
}

/// A status following a newly received diagnostic reply, for commands that depend on switches.
pub fn fresh_diagnostic_status(
    context: &OperationContext,
    timeout_message: &str,
) -> impl Future<Output = MachineResult<Telemetry>> + use<> {
    let session = context.session.clone();
    let after = session.store.sequence();
    let diagnostics_after = session.diagnostics().map_or(0, |diagnostics| diagnostics.sequence);
    session.request_status(true);
    let watched = session.clone();
    session.store.wait_for(
        move |_| watched.diagnostics().map_or(0, |diagnostics| diagnostics.sequence) > diagnostics_after,
        StatusWait::new(PREFLIGHT_MS, timeout_message, &context.signal).after(after),
    )
}

pub fn remaining(clock: &Clock, deadline: f64) -> f64 {
    (deadline - clock()).max(1.0)
}

/// Waits until the firmware proves the machine ready before an automatic command takes
/// ownership of acknowledgements after a boot; at once where it needs no proof.
pub async fn wait_until_ready(context: &OperationContext, label: &str) -> MachineResult<()> {
    let Some(readiness) = context.adapter.readiness() else { return Ok(()) };
    let session = &context.session;
    if readiness.ready(session.identity_reply_state(), None) {
        return Ok(());
    }
    let deadline = context.now() + AUTOMATIC_READY_MS;
    let timeout_message = format!("The controller did not become ready for {label}. No command was sent.");
    while context.now() < deadline {
        context.signal.check()?;
        let after = session.store.sequence();
        // Only this read-only query is repeated. The automatic command is never retried.
        session.send_quiet(&readiness.query())?;
        session.request_status(true);
        let watched = session.clone();
        let ready = session
            .store
            .wait_for(
                move |telemetry| readiness.ready(watched.identity_reply_state(), Some(telemetry)),
                StatusWait::new(
                    IDENTITY_PROBE_MS.min(remaining(&context.clock, deadline)),
                    timeout_message.clone(),
                    &context.signal,
                )
                .after(after),
            )
            .await;
        match ready {
            Ok(_) => return Ok(()),
            Err(error) if error.is(MachineErrorCode::Timeout) => {}
            Err(error) => return Err(error),
        }
    }
    Err(timeout(timeout_message))
}

pub fn require_admission(
    context: &OperationContext,
    request: AdmissionRequest<'_>,
    telemetry: &Telemetry,
) -> MachineResult<()> {
    match (context.admit)(request, telemetry) {
        Admission::Allow => Ok(()),
        Admission::Refuse(reason) => Err(refused(reason)),
        Admission::Defer(reason) => Err(MachineError::new(MachineErrorCode::Busy, reason)),
    }
}

/// The acknowledgement of the command about to be sent. Taken before sending; a failure report
/// instead of the acknowledgement fails it.
pub fn expect_acknowledgement(
    context: &OperationContext,
    label: &str,
    timeout_ms: f64,
) -> impl Future<Output = MachineResult<()>> + use<> {
    let label = label.to_owned();
    let timeout_message = format!("The machine did not acknowledge {label}.");
    context.session.expect(
        move |event| {
            let Some(line) = event.line() else { return ReplyVerdict::Ignored };
            if line.kind == LineKind::Ack {
                return ReplyVerdict::Done(());
            }
            if line.kind.is_failure() {
                return ReplyVerdict::Fail(rejected(format!(
                    "The machine rejected {label}: {}",
                    excerpt(&line.text)
                )));
            }
            ReplyVerdict::Ignored
        },
        ReplyOptions::new(timeout_ms, timeout_message, &context.signal),
    )
}

/// Whether an event is a late acknowledgement, which a drain swallows.
pub fn is_acknowledgement(event: &ReplyEvent) -> bool {
    event.line().is_some_and(|line| line.kind == LineKind::Ack)
}
