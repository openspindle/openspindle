//! The Makera stream, read: frames, text assembly and diagnostics merging.

use crate::firmware::adapter::{FirmwareEvent, FirmwareInterpreter, InboundFrame, ProtocolError};

use super::codec::{FrameDecoder, frame_types};
use super::lines::classify_line;
use super::status::{
    Diagnostics, Reported, Status, parse_diagnostics, parse_model_line, parse_model_state, parse_status,
};

/// An unterminated text line longer than this (in UTF-16 code units) is not a Makera reply.
const MAX_PENDING_TEXT: usize = 8192;

fn without_bom(text: &str) -> &str {
    text.strip_prefix(|c: char| u32::from(c) == 0xfeff).unwrap_or(text)
}

/// One payload as UTF-8, as `TextDecoder.decode` reads it: malformed bytes become U+FFFD, and a
/// leading byte-order mark is dropped.
fn decode(payload: &[u8]) -> String {
    without_bom(&String::from_utf8_lossy(payload)).to_owned()
}

/// UTF-8 across payloads, as `TextDecoder.decode` with `stream: true` reads it: a sequence cut
/// at the end of a payload waits for the next, and a byte-order mark that starts the stream is
/// dropped.
#[derive(Debug, Default)]
struct Utf8Stream {
    pending: Vec<u8>,
    started: bool,
}

impl Utf8Stream {
    fn decode(&mut self, payload: &[u8]) -> String {
        let mut bytes = std::mem::take(&mut self.pending);
        bytes.extend_from_slice(payload);
        let mut text = String::new();
        let mut rest = bytes.as_slice();
        loop {
            match std::str::from_utf8(rest) {
                Ok(valid) => {
                    text.push_str(valid);
                    rest = &[];
                    break;
                }
                Err(error) => {
                    let (valid, after) = rest.split_at(error.valid_up_to());
                    text.push_str(&String::from_utf8_lossy(valid));
                    match error.error_len() {
                        Some(length) => {
                            text.push(char::REPLACEMENT_CHARACTER);
                            rest = after.get(length..).unwrap_or_default();
                        }
                        None => {
                            rest = after;
                            break;
                        }
                    }
                }
            }
        }
        self.pending = rest.to_vec();
        if !self.started && !text.is_empty() {
            self.started = true;
            return without_bom(&text).to_owned();
        }
        text
    }
}

/// Text lines from one channel's payloads; the unterminated rest waits for the next.
#[derive(Debug, Default)]
struct LineAssembler {
    decoder: Utf8Stream,
    pending: String,
}

impl LineAssembler {
    fn push(&mut self, payload: &[u8]) -> Result<Vec<String>, ProtocolError> {
        let decoded = self.decoder.decode(payload);
        self.pending.push_str(&decoded);
        let complete = match self.pending.rfind('\n') {
            Some(end) => {
                let rest = self.pending.split_off(end + 1);
                std::mem::replace(&mut self.pending, rest)
            }
            None => String::new(),
        };
        if self.pending.encode_utf16().count() > MAX_PENDING_TEXT {
            return Err(ProtocolError("Machine text response exceeded its limit.".into()));
        }
        Ok(complete
            .split_terminator('\n')
            .map(|line| line.strip_suffix('\r').unwrap_or(line).to_owned())
            .collect())
    }
}

/// Reads one connection's stream from a Makera controller.
#[derive(Debug, Default)]
pub struct MakeraInterpreter {
    decoder: FrameDecoder,
    normal: LineAssembler,
    config: LineAssembler,
    diagnostics: Option<Diagnostics>,
}

impl MakeraInterpreter {
    pub fn new() -> Self {
        Self::default()
    }
}

fn unsupported() -> ProtocolError {
    ProtocolError("Unsupported machine model.".into())
}

impl FirmwareInterpreter for MakeraInterpreter {
    fn push(&mut self, chunk: &[u8], now: f64) -> Result<Vec<FirmwareEvent>, ProtocolError> {
        let frames = self.decoder.push(chunk).map_err(|error| ProtocolError(error.0))?;
        let mut events = vec![];
        for frame in frames {
            match frame.kind {
                frame_types::STATUS => {
                    let raw = decode(&frame.payload);
                    match parse_status(&raw, now, self.diagnostics.as_ref()) {
                        Some(Reported::Unsupported) => return Err(unsupported()),
                        Some(Reported::Supported(Status { telemetry, identity })) => {
                            events.push(FirmwareEvent::Status {
                                telemetry: Box::new(telemetry),
                                identity,
                                raw,
                            });
                        }
                        None => {}
                    }
                }
                frame_types::DIAGNOSTICS => {
                    let raw = decode(&frame.payload);
                    if let Some(diagnostics) = parse_diagnostics(&raw, now) {
                        self.diagnostics = Some(diagnostics.clone());
                        events.push(FirmwareEvent::Diagnostics { telemetry: diagnostics, raw });
                    }
                }
                frame_types::LOAD_INFO => {
                    events
                        .extend(self.config.push(&frame.payload)?.into_iter().map(FirmwareEvent::ConfigLine));
                }
                frame_types::LOAD_ERROR => events.push(FirmwareEvent::ConfigError),
                frame_types::NORMAL_INFO => {
                    for text in self.normal.push(&frame.payload)? {
                        match parse_model_line(&text) {
                            Some(Reported::Unsupported) => return Err(unsupported()),
                            Some(Reported::Supported(identity)) => events
                                .push(FirmwareEvent::Identity { identity, state: parse_model_state(&text) }),
                            None if !text.trim().is_empty() => {
                                events.push(FirmwareEvent::Line(classify_line(&text)));
                            }
                            None => {}
                        }
                    }
                }
                kind if (frame_types::FILE_START..=frame_types::FILE_RETRY).contains(&kind) => {
                    events.push(FirmwareEvent::Transfer(InboundFrame { kind, payload: frame.payload }));
                }
                _ => {}
            }
        }
        Ok(events)
    }
}
