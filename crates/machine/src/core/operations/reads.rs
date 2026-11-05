//! Reads of what the machine stores and reports: its anchors, its height
//! map, its switches. None of them changes anything.

use openspindle_machine_contract::anchors::AnchorConfiguration;
use openspindle_machine_contract::command_rules::{AdmissionRequest, Operation};
use openspindle_machine_contract::height_map::{HEIGHT_MAP_RESPONSE_BYTES, HeightMap};
use openspindle_machine_contract::snapshot::ToolSetterReading;
use openspindle_machine_contract::switches::SwitchReport;
use openspindle_machine_contract::telemetry::MachineState;

use crate::firmware::adapter::{AnchorsProtocol, LineKind, excerpt};

use super::super::errors::{MachineError, MachineErrorCode, MachineResult, refused, rejected};
use super::super::session::{MachineSession, ReplyEvent, ReplyOptions, ReplyVerdict};
use super::context::{OperationContext, fresh_status, require_admission};

const ANCHOR_KEY_MS: f64 = 8000.0;
const HEIGHT_MAP_MS: f64 = 8000.0;
const SWITCHES_MS: f64 = 5000.0;
const TOOL_SETTER_MS: f64 = 5000.0;
/// Stray replies after a read are swallowed for this long.
const DRAIN_MS: f64 = 200.0;
/// A cancelled grid read may still be streaming rows.
const CANCELLED_READ_DRAIN_MS: f64 = 2000.0;

/// The machine's stored anchors, as its firmware adapter reads and writes them.
pub type AnchorSettings = &'static dyn AnchorsProtocol;

pub fn reply_text(event: &ReplyEvent) -> Option<&str> {
    match event {
        ReplyEvent::Line(line) => Some(&line.text),
        ReplyEvent::ConfigLine(text) => Some(text),
        _ => None,
    }
}

/// Whether the latest status reports the device idle, with no job.
pub(super) fn is_idle(session: &MachineSession) -> bool {
    session
        .store
        .telemetry()
        .is_some_and(|current| current.state == MachineState::Idle && current.job.is_none())
}

/// Keeps the anchor settings' replies that arrive late away from later operations.
pub fn drain_anchor_replies(session: &MachineSession, anchors: AnchorSettings) {
    session.drain_for(DRAIN_MS, move |event| match event {
        ReplyEvent::ConfigLine(_) => true,
        ReplyEvent::Line(line) => anchors.is_reply(&line.text),
        _ => false,
    });
}

/// The anchors the machine stores, read one keyed setting at a time. The configurator sends no
/// acknowledgement.
pub async fn read_anchor_configuration(context: &OperationContext) -> MachineResult<AnchorConfiguration> {
    let Some(anchors) = context.adapter.anchors() else {
        return Err(refused("This machine does not store anchors."));
    };
    let before =
        fresh_status(context, "Timed out waiting for fresh machine status. Anchors were not read.").await?;
    require_admission(context, AdmissionRequest::Operation(Operation::ReadAnchors), &before)?;
    let values = read_anchor_values(context, anchors).await?;
    build_anchors(anchors, &values, context.now())
}

/// The anchors from the values of the settings.
pub(super) fn build_anchors(
    anchors: AnchorSettings,
    values: &[f64],
    fetched_at: f64,
) -> MachineResult<AnchorConfiguration> {
    let configuration = anchors.build(values, fetched_at);
    configuration.validate().map_err(|_| rejected("Firmware anchor coordinates are invalid."))?;
    Ok(configuration)
}

/// The values of the anchor settings, in the order of their keys, while the device stays idle.
pub async fn read_anchor_values(
    context: &OperationContext,
    anchors: AnchorSettings,
) -> MachineResult<Vec<f64>> {
    let session = &context.session;
    let result = async {
        let mut values = Vec::with_capacity(anchors.keys().len());
        for &key in anchors.keys() {
            if !is_idle(session) {
                return Err(MachineError::new(
                    MachineErrorCode::Cancelled,
                    "Anchor retrieval stopped because the machine is no longer idle. Retry when it is idle.",
                ));
            }
            let reply = session.request(
                vec![anchors.query(key)],
                move |event| {
                    if matches!(event, ReplyEvent::ConfigError) {
                        return ReplyVerdict::Fail(rejected("Firmware could not read anchor settings."));
                    }
                    let Some(text) = reply_text(event) else { return ReplyVerdict::Ignored };
                    if event.line().is_some_and(|line| line.kind.is_failure()) {
                        return ReplyVerdict::Fail(rejected(format!(
                            "Firmware rejected anchor retrieval: {}",
                            excerpt(text)
                        )));
                    }
                    match anchors.parse(text, key) {
                        None if anchors.is_reply(text) => ReplyVerdict::Consumed,
                        None => ReplyVerdict::Ignored,
                        Some(None) => ReplyVerdict::Fail(rejected(format!(
                            "Firmware setting {key} is unavailable or invalid."
                        ))),
                        Some(Some(value)) => ReplyVerdict::Done(value),
                    }
                },
                ReplyOptions::new(
                    ANCHOR_KEY_MS,
                    format!("Timed out reading firmware setting {key}."),
                    &context.signal,
                )
                .quiet(),
            );
            values.push(reply.await?);
        }
        Ok(values)
    }
    .await;
    drain_anchor_replies(session, anchors);
    result
}

/// Read-only grid display (M375.1), never the command that loads and enables compensation.
pub async fn read_height_map(context: &OperationContext, device_id: &str) -> MachineResult<HeightMap> {
    let session = &context.session;
    let adapter = context.adapter;
    let before =
        fresh_status(context, "Timed out waiting for fresh machine status. No height-map request was sent.")
            .await?;
    require_admission(context, AdmissionRequest::Operation(Operation::ReadHeightMap), &before)?;
    let mut raw = String::new();
    let response = session.request(
        vec![adapter.height_map().query()],
        move |event| {
            let Some(line) = event.line() else { return ReplyVerdict::Ignored };
            if line.kind == LineKind::Ack {
                raw.push_str("ok\n");
                return ReplyVerdict::Done(std::mem::take(&mut raw));
            }
            if line.kind.is_failure() {
                return ReplyVerdict::Fail(rejected(format!(
                    "The machine rejected the height-map read: {}",
                    excerpt(&line.text)
                )));
            }
            if raw.len() + line.text.len() + 1 > HEIGHT_MAP_RESPONSE_BYTES {
                return ReplyVerdict::Fail(rejected("Height map response exceeded its size limit."));
            }
            raw.push_str(&line.text);
            raw.push('\n');
            ReplyVerdict::Consumed
        },
        ReplyOptions::new(
            HEIGHT_MAP_MS,
            "Height-map retrieval timed out. The request was not retried.",
            &context.signal,
        ),
    );
    let complete = match response.await {
        Ok(complete) => complete,
        Err(error) => {
            // Rows may still arrive; keep them (and the acknowledgement) away from later commands.
            session.drain_for(CANCELLED_READ_DRAIN_MS, |event| {
                event.line().is_some_and(|line| matches!(line.kind, LineKind::Info | LineKind::Ack))
            });
            return Err(error);
        }
    };
    session.drain_all(DRAIN_MS);
    adapter.height_map().parse(&complete, context.now(), device_id).map_err(rejected)
}

/// The machine's switches as it reads them now (`FirmwareAdapter::switches`): it changes nothing.
pub async fn read_switches(context: &OperationContext) -> MachineResult<SwitchReport> {
    let session = &context.session;
    let Some(switches) = context.adapter.switches() else {
        return Err(refused("This machine does not report its switches."));
    };
    let before =
        fresh_status(context, "Timed out waiting for fresh machine status. The switches were not read.")
            .await?;
    require_admission(context, AdmissionRequest::Operation(Operation::ReadSwitches), &before)?;
    let mut report: Option<SwitchReport> = None;
    let response = session.request(
        vec![switches.query()],
        move |event| {
            let Some(line) = event.line() else { return ReplyVerdict::Ignored };
            if let Some(parsed) = switches.parse(&line.text) {
                report = Some(parsed);
                return ReplyVerdict::Consumed;
            }
            if line.kind == LineKind::Ack
                && let Some(report) = report.take()
            {
                return ReplyVerdict::Done(report);
            }
            if line.kind.is_failure() {
                return ReplyVerdict::Fail(rejected(format!(
                    "The machine rejected the switch read: {}",
                    excerpt(&line.text)
                )));
            }
            ReplyVerdict::Ignored
        },
        ReplyOptions::new(
            SWITCHES_MS,
            "Reading the switches timed out. It was not retried.",
            &context.signal,
        ),
    );
    let read = response.await?;
    session.drain_all(DRAIN_MS);
    Ok(SwitchReport { at: context.now(), ..read })
}

/// What the machine's tool setter measured for the tool in its spindle
/// (`FirmwareAdapter::tool_setter`): it moves nothing, and is never retried.
pub async fn read_tool_setter(context: &OperationContext) -> MachineResult<ToolSetterReading> {
    let session = &context.session;
    let Some(tool_setter) = context.adapter.tool_setter() else {
        return Err(refused("This machine does not report its tool setter."));
    };
    let before =
        fresh_status(context, "Timed out waiting for fresh machine status. The tool setter was not read.")
            .await?;
    if let Some(refusal) = tool_setter.admit(&before) {
        return Err(refused(refusal));
    }
    let read_at = context.now();
    let response = session.request(
        vec![tool_setter.query()],
        move |event| {
            let Some(line) = event.line() else { return ReplyVerdict::Ignored };
            match tool_setter.parse(&line.text, read_at) {
                Some(Ok(reading)) => return ReplyVerdict::Done(reading),
                Some(Err(reason)) => return ReplyVerdict::Fail(rejected(reason)),
                None => {}
            }
            if line.kind.is_failure() {
                return ReplyVerdict::Fail(rejected(format!(
                    "The machine rejected the tool setter read: {}",
                    excerpt(&line.text)
                )));
            }
            ReplyVerdict::Ignored
        },
        ReplyOptions::new(
            TOOL_SETTER_MS,
            "Reading the tool setter timed out. It was not retried.",
            &context.signal,
        ),
    );
    let read = response.await;
    // Its acknowledgement follows the reading.
    session.drain_all(DRAIN_MS);
    read
}
