//! Setting the machine's clock.

use crate::firmware::adapter::excerpt;

use super::super::errors::{MachineResult, refused, rejected};
use super::super::session::{ReplyOptions, ReplyVerdict};
use super::context::{OperationContext, fresh_status};

const CLOCK_MS: f64 = 5000.0;
/// How far the machine's clock may be from ours before it is set, seconds.
const CLOCK_TOLERANCE_S: f64 = 10.0;
/// Stray replies after the read are swallowed for this long.
const DRAIN_MS: f64 = 200.0;

/// Sets the machine's clock to ours when it is more than `CLOCK_TOLERANCE_S` off, as Makera's
/// own apps do on connecting: the machine dates the files it writes by it. Returns whether it
/// set it.
pub async fn sync_clock(context: &OperationContext) -> MachineResult<bool> {
    let session = &context.session;
    let Some(machine_clock) = context.adapter.clock() else {
        return Err(refused("This machine has no clock to set."));
    };
    let before =
        fresh_status(context, "Timed out waiting for fresh machine status. The clock was not read.").await?;
    if let Some(refusal) = machine_clock.admit(&before) {
        return Err(refused(refusal));
    }
    let adapter = context.adapter;
    let machine_seconds = session
        .request(
            vec![machine_clock.query()],
            move |event| {
                let Some(line) = event.line() else { return ReplyVerdict::Ignored };
                if let Some(seconds) = adapter.clock().and_then(|clock| clock.parse(&line.text)) {
                    return ReplyVerdict::Done(seconds);
                }
                if line.kind.is_failure() {
                    return ReplyVerdict::Fail(rejected(format!(
                        "The machine rejected the clock read: {}",
                        excerpt(&line.text)
                    )));
                }
                ReplyVerdict::Ignored
            },
            ReplyOptions::new(CLOCK_MS, "Reading the machine's clock timed out.", &context.signal).quiet(),
        )
        .await?;
    session.drain_all(DRAIN_MS);
    let seconds = machine_clock.seconds(context.now());
    if (machine_seconds - seconds).abs() <= CLOCK_TOLERANCE_S {
        return Ok(false);
    }
    session.send_quiet(&machine_clock.set(seconds))?;
    Ok(true)
}
