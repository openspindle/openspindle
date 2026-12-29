//! The recent exchange with the device, for diagnosing firmware
//! behaviour on real hardware: a bounded ring of text in which the oldest entries drop out.
//! Program contents never enter it (transfer blocks are summarised), so exporting it shares only
//! the protocol.
//!
//! The part people read is also kept as the console, followed live: commands, replies and notes,
//! without status polling and transfer blocks. Both are shared with the controller's handle, on
//! other threads, so they sit behind a mutex.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard};

use openspindle_machine_contract::console::{ConsoleDirection, ConsoleEntry, ConsoleTone};
use tokio::sync::broadcast;

use crate::firmware::adapter::{FirmwareEvent, LineKind, OutboundFrame, Payload};

use super::ports::Clock;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TraceDirection {
    Sent,
    Received,
    Note,
}

impl TraceDirection {
    fn mark(self) -> &'static str {
        match self {
            Self::Sent => "→",
            Self::Received => "←",
            Self::Note => "•",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TraceEntry {
    pub at: f64,
    pub direction: TraceDirection,
    pub text: String,
}

/// How the console shows an entry: its tone, and its own text when that differs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    pub tone: ConsoleTone,
    pub text: Option<String>,
}

impl Shown {
    pub fn tone(tone: ConsoleTone) -> Self {
        Self { tone, text: None }
    }
}

/// About an hour and a half of idle polling, or half an hour of a job's faster polling.
const CAPACITY: usize = 20_000;
const TEXT_LIMIT: usize = 240;
/// Polling stays out of the console, so this lasts much longer than the trace.
const CONSOLE_CAPACITY: usize = 1000;
const CONSOLE_TEXT_LIMIT: usize = 1000;
/// The longest transfer payload the trace shows as text, as a cancel's reason.
const FRAME_TEXT_LIMIT: usize = 64;

fn frame_type(kind: u8) -> String {
    format!("0x{kind:02x}")
}

fn clip(text: &str, limit: usize) -> String {
    match text.char_indices().nth(limit) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_owned(),
    }
}

/// Control characters in caret notation (the halt byte reads ^X), trailing line breaks dropped.
fn readable(text: &str) -> String {
    let mut shown = String::with_capacity(text.len());
    for character in text.trim_end().chars() {
        let code = character as u32;
        if code == 9 || (code >= 32 && code != 127) {
            shown.push(character);
        } else if code == 127 {
            shown.push_str("^?");
        } else {
            shown.push('^');
            shown.push(char::from_u32(code + 64).unwrap_or('?'));
        }
    }
    shown
}

/// A received transfer frame by type and size, with its payload when that is short text.
fn describe_frame(payload: &[u8], kind: u8) -> String {
    let size = format!("frame {} · {} bytes", frame_type(kind), payload.len());
    if payload.is_empty() || payload.len() > FRAME_TEXT_LIMIT {
        return size;
    }
    let text = String::from_utf8_lossy(payload);
    let printable = text.trim_end().chars().all(|character| {
        let code = character as u32;
        code == 9 || (32..127).contains(&code)
    });
    if printable && !text.trim().is_empty() { format!("{size} · \"{}\"", text.trim()) } else { size }
}

/// Text frames as sent; binary frames (file transfer blocks) by type and size only.
pub fn describe_outbound(frame: &OutboundFrame) -> String {
    match &frame.payload {
        Payload::Text(text) => text.clone(),
        Payload::Bytes(bytes) => format!("frame {} · {} bytes", frame_type(frame.kind), bytes.len()),
    }
}

fn line_kind(kind: LineKind) -> &'static str {
    match kind {
        LineKind::Ack => "ack",
        LineKind::Error => "error",
        LineKind::Rejection => "rejection",
        LineKind::Alarm => "alarm",
        LineKind::Halt => "halt",
        LineKind::Abort => "abort",
        LineKind::AutomationDone => "automation-done",
        LineKind::JobFault => "job-fault",
        LineKind::Info => "info",
    }
}

pub fn describe_inbound(event: &FirmwareEvent) -> String {
    match event {
        FirmwareEvent::Status { raw, .. } | FirmwareEvent::Diagnostics { raw, .. } => raw.clone(),
        FirmwareEvent::Identity { identity, state } => format!(
            "identity · {}{}{}",
            identity.model,
            if identity.atc { " · ATC" } else { "" },
            state.map(|state| format!(" · {}", state.name())).unwrap_or_default()
        ),
        FirmwareEvent::Line(line) => format!("{} [{}]", line.text, line_kind(line.kind)),
        FirmwareEvent::ConfigLine(text) => format!("config · {text}"),
        FirmwareEvent::ConfigError => "config · error".to_owned(),
        FirmwareEvent::Transfer(frame) => describe_frame(&frame.payload, frame.kind),
    }
}

/// Replies as the console shows them; status reports and transfer frames stay in the trace.
pub fn console_reply(event: &FirmwareEvent) -> Option<Shown> {
    match event {
        FirmwareEvent::Line(line) => {
            let tone = match line.kind {
                LineKind::Ack => ConsoleTone::Quiet,
                kind if kind.is_failure() => ConsoleTone::Failure,
                _ => ConsoleTone::Plain,
            };
            Some(Shown { tone, text: Some(line.text.clone()) })
        }
        FirmwareEvent::Identity { .. } | FirmwareEvent::ConfigLine(_) => {
            Some(Shown::tone(ConsoleTone::Plain))
        }
        FirmwareEvent::ConfigError => Some(Shown::tone(ConsoleTone::Failure)),
        FirmwareEvent::Status { .. } | FirmwareEvent::Diagnostics { .. } | FirmwareEvent::Transfer(_) => None,
    }
}

/// Oldest first; the oldest entry drops out once it is full.
struct Ring<T> {
    items: VecDeque<T>,
    capacity: usize,
}

impl<T: Clone> Ring<T> {
    fn new(capacity: usize) -> Self {
        Self { items: VecDeque::new(), capacity }
    }

    fn push(&mut self, entry: T) {
        if self.items.len() == self.capacity {
            self.items.pop_front();
        }
        self.items.push_back(entry);
    }

    fn list(&self) -> Vec<T> {
        self.items.iter().cloned().collect()
    }
}

struct State {
    ring: Ring<TraceEntry>,
    console: Ring<ConsoleEntry>,
    sequence: u64,
}

/// The protocol trace and the console, shared by the controller and its handle.
#[derive(Clone)]
pub struct ProtocolTrace {
    state: Arc<Mutex<State>>,
    console: broadcast::Sender<ConsoleEntry>,
    clock: Clock,
}

impl ProtocolTrace {
    pub fn new(clock: Clock) -> Self {
        let state = State { ring: Ring::new(CAPACITY), console: Ring::new(CONSOLE_CAPACITY), sequence: 0 };
        Self { state: Arc::new(Mutex::new(state)), console: broadcast::channel(CONSOLE_CAPACITY).0, clock }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Notes always show in the console too; sent and received entries only when `shown`.
    pub fn record(&self, direction: TraceDirection, text: &str, shown: Option<Shown>) {
        let at = (self.clock)();
        let mut state = self.state();
        state.ring.push(TraceEntry { at, direction, text: clip(text, TEXT_LIMIT) });
        if shown.is_none() && direction != TraceDirection::Note {
            return;
        }
        let (tone, shown_text) = shown.map_or((ConsoleTone::Plain, None), |shown| (shown.tone, shown.text));
        let entry = ConsoleEntry {
            sequence: state.sequence,
            at,
            direction: match direction {
                TraceDirection::Sent => ConsoleDirection::Sent,
                TraceDirection::Received => ConsoleDirection::Received,
                TraceDirection::Note => ConsoleDirection::Note,
            },
            text: clip(&readable(shown_text.as_deref().unwrap_or(text)), CONSOLE_TEXT_LIMIT),
            tone,
        };
        state.sequence += 1;
        state.console.push(entry.clone());
        drop(state);
        // No receiver is not an error: nobody watches the console.
        let _ = self.console.send(entry);
    }

    pub fn note(&self, text: &str) {
        self.record(TraceDirection::Note, text, None);
    }

    /// A note for the trace only: the console does not show it.
    pub fn trace_note(&self, text: &str) {
        let at = (self.clock)();
        self.state().ring.push(TraceEntry {
            at,
            direction: TraceDirection::Note,
            text: clip(text, TEXT_LIMIT),
        });
    }

    /// Oldest first.
    pub fn entries(&self) -> Vec<TraceEntry> {
        self.state().ring.list()
    }

    /// The console so far, oldest first.
    pub fn console_backlog(&self) -> Vec<ConsoleEntry> {
        self.state().console.list()
    }

    /// New console entries as they are recorded. A slow reader skips entries.
    pub fn watch_console(&self) -> broadcast::Receiver<ConsoleEntry> {
        self.console.subscribe()
    }
}

/// An ISO 8601 UTC time, to the millisecond, of milliseconds since the epoch.
fn iso_time(at: f64) -> String {
    let total_ms = at.max(0.0) as i64;
    let (seconds, ms) = (total_ms.div_euclid(1000), total_ms.rem_euclid(1000));
    let (days, rest) = (seconds.div_euclid(86_400), seconds.rem_euclid(86_400));
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{ms:03}Z",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

/// One line per entry: time, direction and text, with control characters escaped.
pub fn format_trace(entries: &[TraceEntry]) -> String {
    let mut text = String::new();
    for entry in entries {
        let quoted = serde_json::to_string(&entry.text).unwrap_or_default();
        let escaped = quoted.get(1..quoted.len().saturating_sub(1)).unwrap_or("");
        text.push_str(&format!("{} {} {escaped}\n", iso_time(entry.at), entry.direction.mark()));
    }
    if text.is_empty() {
        text.push('\n');
    }
    text
}
