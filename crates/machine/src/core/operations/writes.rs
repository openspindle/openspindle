//! Storing anchors in the machine's configuration, verified by reading
//! them back.

use openspindle_machine_contract::anchors::{AnchorConfiguration, WriteAnchorsRequest};
use openspindle_machine_contract::command_rules::{AdmissionRequest, Operation};

use crate::firmware::adapter::{Confirmation, OutboundFrame, excerpt};

use super::super::errors::{MachineError, MachineErrorCode, MachineResult, refused, rejected};
use super::super::session::{ReplyEvent, ReplyOptions, ReplyVerdict};
use super::context::{OperationContext, fresh_status, require_admission};
use super::reads::{
    AnchorSettings, build_anchors, drain_anchor_replies, is_idle, read_anchor_values, reply_text,
};

const ANCHOR_SETTING_MS: f64 = 8000.0;

/// Stores the machine's own anchors in its configuration, one keyed setting at a time as the
/// machine confirms each, then reads every setting back: they must hold what was written. Nothing
/// is retried. `sending` is called before the first setting leaves; from then on, what the
/// machine stores is known only from a read.
pub async fn write_anchor_configuration(
    context: &OperationContext,
    request: &WriteAnchorsRequest,
    sending: impl FnOnce(),
) -> MachineResult<AnchorConfiguration> {
    let session = &context.session;
    let Some((anchors, write)) =
        context.adapter.anchors().and_then(|anchors| Some((anchors, anchors.write()?)))
    else {
        return Err(refused("This machine's anchors cannot be changed."));
    };
    let values = write
        .values(&request.anchors)
        .map_err(|message| MachineError::new(MachineErrorCode::Invalid, message))?;
    let before =
        fresh_status(context, "Timed out waiting for fresh machine status. The anchors were not changed.")
            .await?;
    require_admission(context, AdmissionRequest::Operation(Operation::WriteAnchors), &before)?;
    sending();
    let sent = async {
        for (&key, &value) in anchors.keys().iter().zip(&values) {
            store_setting(
                context,
                anchors,
                write.command(key, value),
                move |text| write.confirm(text, key, value),
                &format!("firmware setting {key}"),
            )
            .await?;
        }
        Ok(())
    }
    .await;
    drain_anchor_replies(session, anchors);
    sent?;
    let stored = read_anchor_values(context, anchors).await?;
    if values.iter().enumerate().any(|(index, value)| stored.get(index) != Some(value)) {
        return Err(MachineError::new(
            MachineErrorCode::Unverified,
            "The machine reads back other anchor positions than those written.",
        ));
    }
    build_anchors(anchors, &stored, context.now())
}

/// Sends one setting while the device stays idle and waits for the machine to confirm it.
async fn store_setting(
    context: &OperationContext,
    anchors: AnchorSettings,
    frame: OutboundFrame,
    confirm: impl Fn(&str) -> Option<Confirmation> + 'static,
    name: &str,
) -> MachineResult<()> {
    let session = &context.session;
    if !is_idle(session) {
        return Err(MachineError::new(
            MachineErrorCode::Cancelled,
            "Writing the anchors stopped because the machine is no longer idle.",
        ));
    }
    session
        .request(
            vec![frame],
            move |event| {
                if matches!(event, ReplyEvent::ConfigError) {
                    return ReplyVerdict::Fail(rejected("Firmware could not store anchor settings."));
                }
                let Some(text) = reply_text(event) else { return ReplyVerdict::Ignored };
                if event.line().is_some_and(|line| line.kind.is_failure()) {
                    return ReplyVerdict::Fail(rejected(format!(
                        "Firmware rejected the anchor setting: {}",
                        excerpt(text)
                    )));
                }
                match confirm(text) {
                    None if anchors.is_reply(text) => ReplyVerdict::Consumed,
                    None => ReplyVerdict::Ignored,
                    Some(Confirmation::Refused(reason)) => ReplyVerdict::Fail(rejected(reason)),
                    Some(Confirmation::Confirmed) => ReplyVerdict::Done(()),
                }
            },
            ReplyOptions::new(ANCHOR_SETTING_MS, format!("Timed out storing {name}."), &context.signal),
        )
        .await
}
