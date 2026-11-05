//! A line typed in the console.

use openspindle_machine_contract::command_rules::{AdmissionRequest, Operation};

use super::super::errors::{MachineErrorCode, MachineResult};
use super::context::{
    OperationContext, expect_acknowledgement, fresh_status, is_acknowledgement, require_admission,
};

/// How long a typed line waits for its acknowledgement; some shell commands send none.
const CONSOLE_REPLY_MS: f64 = 5000.0;
/// A late acknowledgement is swallowed for this long, so no later command takes it.
const LATE_ACK_DRAIN_MS: f64 = 2000.0;

/// Sends a line typed in the console, admitted against fresh status like any command, and waits
/// for its acknowledgement; the machine's refusal fails it. Its replies show in the console. A
/// line the firmware answers without an acknowledgement ends after a while.
pub async fn send_console_line(context: &OperationContext, line: &str) -> MachineResult<()> {
    let session = &context.session;
    let before =
        fresh_status(context, "Timed out waiting for fresh machine status. The line was not sent.").await?;
    require_admission(context, AdmissionRequest::Operation(Operation::Console), &before)?;
    let reply = expect_acknowledgement(context, "the line", CONSOLE_REPLY_MS);
    session.send(&context.adapter.console_line(line))?;
    session.request_status(true);
    match reply.await {
        Err(error) if error.is(MachineErrorCode::Timeout) => {
            session.drain_for(LATE_ACK_DRAIN_MS, is_acknowledgement);
            Ok(())
        }
        result => result,
    }
}
