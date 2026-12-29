//! Sends one command and proves it took effect.

use openspindle_machine_contract::command_rules::AdmissionRequest;
use openspindle_machine_contract::commands::MachineCommand;
use openspindle_machine_contract::telemetry::MachineState;

use super::super::abort::AbortSignal;
use super::super::errors::{MachineError, MachineErrorCode, MachineResult};
use super::super::telemetry_store::StatusWait;
use super::context::{
    OperationContext, expect_acknowledgement, fresh_diagnostic_status, fresh_status, is_acknowledgement,
    remaining, require_admission, wait_until_ready,
};

/// A late acknowledgement from an unverified command is swallowed for this long.
const LATE_ACK_DRAIN_MS: f64 = 2000.0;

/// Sends one command and proves it took effect. Without a program stream the proof is the
/// acknowledgement and a telemetry post-condition; while a program streams, played lines produce
/// their own acknowledgements, so only telemetry counts.
pub async fn execute_command(
    context: &OperationContext,
    command: &MachineCommand,
    preflight_signal: Option<&AbortSignal>,
) -> MachineResult<()> {
    let session = &context.session;
    let label = command.kind().label().to_lowercase();
    let automatic_off = matches!(command, MachineCommand::LightOffWhenIdle { .. });
    // A renderer may invalidate its idle cycle while preflight waits. Once sent, only the
    // controller's original signal may stop acknowledgement and state verification.
    let preflight = match preflight_signal {
        Some(signal) if automatic_off => context.with_signal(signal),
        _ => context.clone(),
    };
    if automatic_off {
        preflight.signal.check()?;
        wait_until_ready(&preflight, &label).await?;
    }
    let message = "Timed out waiting for fresh machine status. No command was sent.";
    let mut before = if automatic_off {
        fresh_diagnostic_status(&preflight, message).await?
    } else {
        fresh_status(&preflight, message).await?
    };
    if automatic_off {
        preflight.signal.check()?;
        // A later report in the same received chunk may already have switched the light off.
        // Recheck the latest diagnostic and machine state immediately before the command leaves.
        let diagnostics = session.diagnostics();
        before = session.telemetry().unwrap_or(before);
        before.light_on = diagnostics.as_ref().and_then(|diagnostics| diagnostics.telemetry.light_on);
        before.spindle_on = diagnostics.as_ref().and_then(|diagnostics| diagnostics.telemetry.spindle_on);
    }
    require_admission(context, AdmissionRequest::Command(command), &before)?;
    let plan = context.adapter.plan(command, &before);
    let streaming = context.streaming();
    let deadline = context.now() + plan.timeout_ms as f64;
    let sent = session.store.sequence();
    // Nothing awaited separates this final cancellation check, the reply lease and sending.
    if automatic_off {
        preflight.signal.check()?;
    }
    let acknowledges = plan.acknowledged && !streaming;
    let mut acknowledgement =
        acknowledges.then(|| expect_acknowledgement(context, &label, plan.timeout_ms as f64));
    let mut acknowledged = acknowledgement.is_none();
    let _boost = session.boost_polling();
    let result: MachineResult<()> = async {
        session.send(&plan.frame)?;
        session.request_status(true);
        if let Some(acknowledgement) = acknowledgement.take() {
            acknowledgement.await?;
            session.request_status(true);
        }
        // The lines that follow go one by one, each once the one before it is acknowledged. None
        // goes after Stop (the operation's signal), an alarm or a lost connection: the move stops
        // where the last acknowledged line left it.
        for frame in &plan.then {
            context.signal.check()?;
            if session.telemetry().is_some_and(|telemetry| telemetry.state == MachineState::Alarm) {
                return Err(MachineError::new(
                    MachineErrorCode::Rejected,
                    format!("The machine entered Alarm during {label}."),
                ));
            }
            let acknowledgement = acknowledges
                .then(|| expect_acknowledgement(context, &label, remaining(&context.clock, deadline)));
            session.send(frame)?;
            if let Some(acknowledgement) = acknowledgement {
                acknowledgement.await?;
                session.request_status(true);
            }
        }
        acknowledged = true;
        let starts_from_alarm = plan.starts_from_alarm;
        let verify = plan.verify;
        let alarm_label = label.clone();
        session
            .store
            .wait_for(
                move |after| verify(after, &before),
                StatusWait::new(
                    remaining(&context.clock, deadline),
                    format!("The machine did not confirm {label}."),
                    &context.signal,
                )
                .after(sent)
                .fail_when(move |after| {
                    (after.state == MachineState::Alarm && (acknowledged || !starts_from_alarm)).then(|| {
                        MachineError::new(
                            MachineErrorCode::Rejected,
                            format!("The machine entered Alarm during {alarm_label}."),
                        )
                    })
                }),
            )
            .await?;
        Ok(())
    }
    .await;
    let Err(error) = result else { return Ok(()) };
    if !error.is(MachineErrorCode::Timeout) {
        return Err(error);
    }
    if !acknowledged {
        session.drain_for(LATE_ACK_DRAIN_MS, is_acknowledgement);
    }
    // Unverified motion leaves the machine in an unknown state: isolate it.
    if plan.motion {
        let message = format!(
            "{} Its outcome is unknown; check the machine before reconnecting. No command was retried.",
            error.message
        );
        session.close(Some(&message));
        return Err(MachineError::new(MachineErrorCode::Unverified, message));
    }
    Err(MachineError::new(MachineErrorCode::Unverified, format!("{} Check the machine.", error.message)))
}
