//! The Makera's text replies: how the core treats each line, and the reports a few
//! commands answer with.
//!
//! Word boundaries are ASCII, as JavaScript's; `.` is spelled out as JavaScript's (no line
//! terminator). `str::trim`, `\s` and case-insensitive matching follow Unicode where JavaScript's
//! differ outside ASCII (U+0085, U+FEFF, the Kelvin sign); device text is ASCII.

use std::sync::LazyLock;

use openspindle_machine_contract::switches::{HomeSwitch, SwitchAxis, SwitchEnd, SwitchReport};
use regex::Regex;

use crate::firmware::adapter::{Homed, Line, LineKind};

fn pattern(source: &str) -> Option<Regex> {
    Regex::new(source).ok()
}

/// Ordered: the first matching rule classifies the line.
static RULES: LazyLock<Vec<(LineKind, Regex)>> = LazyLock::new(|| {
    [
        (LineKind::Rejection, r"(?i)^ok(?-u:\b)[^\n\r\x{2028}\x{2029}]*(?-u:\b)invalid(?-u:\b)"),
        (LineKind::Ack, r"(?i)^ok(?:\s|$)"),
        (
            LineKind::Halt,
            r"(?i)^(?:halted(?-u:\b)|!!|[^\n\r\x{2028}\x{2029}]*(?-u:\b)aborted by (?:halt|kill)(?-u:\b))",
        ),
        (LineKind::Abort, r"(?i)^aborted playing(?-u:\b)"),
        (LineKind::Alarm, r"(?i)^alarm[:\s]"),
        (LineKind::Error, r"(?i)^error[:\s]"),
        (
            LineKind::Rejection,
            r"(?i)^(?:can not|not suspended|already suspended|unknown command|unsupported command|invalid command|currently printing|can only jump|not currently playing)(?-u:\b)",
        ),
        (
            LineKind::JobFault,
            r"(?i)^(?:probe failed to complete|finding bed failed|calibration failed to complete|scan failed to complete|file not found|file\.open failed|[^\n\r\x{2028}\x{2029}]*(?-u:\b)(?:upload|download)(?-u:\b)[^\n\r\x{2028}\x{2029}]*(?-u:\b)failed)(?-u:\b)",
        ),
        (LineKind::AutomationDone, r"(?i)^done atc(?-u:\b)"),
    ]
    .into_iter()
    .filter_map(|(kind, source)| Some((kind, pattern(source)?)))
    .collect()
});

/// How the core treats a line.
pub fn classify_line(raw: &str) -> Line {
    let text = raw.trim();
    let kind =
        RULES.iter().find(|(_, pattern)| pattern.is_match(text)).map_or(LineKind::Info, |(kind, _)| *kind);
    Line { text: text.to_owned(), kind }
}

static FILE_SIZE: LazyLock<Option<Regex>> = LazyLock::new(|| pattern(r"^File size (-?[0-9]+)$"));

/// Player.cpp on_main_loop prints "  File size %ld" to every connection once the ESP32 serves the
/// file a play asked for by the CRC-16 of its path, before the player reports progress.
/// A size beyond i64 reads as None, where JavaScript would round it.
pub fn parse_file_size(text: &str) -> Option<i64> {
    FILE_SIZE.as_ref()?.captures(text.trim())?.get(1)?.as_str().parse().ok()
}

static DROPPED_LINE: LazyLock<Option<Regex>> =
    LazyLock::new(|| pattern(r"(?i)^alarm:\s*push queue error at line ([0-9]+)$"));

/// SerialConsole.cpp prints "Alarm:push queue error at line %lu" when a line the ESP32 streams
/// does not fit the player's queue, and the player goes on without it. It counts the file's
/// lines from 0, so the line left out is one more. A line beyond u64 reads as None.
pub fn parse_dropped_line(text: &str) -> Option<u64> {
    let line: u64 = DROPPED_LINE.as_ref()?.captures(text.trim())?.get(1)?.as_str().parse().ok()?;
    line.checked_add(1)
}

static HOMED_ACK: LazyLock<Option<Regex>> = LazyLock::new(|| pattern(r"(?i)\sok\s*$"));
static HOMED_ACK_TAIL: LazyLock<Option<Regex>> = LazyLock::new(|| pattern(r"(?i)\s+ok\s*$"));
static HOMED: LazyLock<Option<Regex>> = LazyLock::new(|| pattern(r"^(?:[XYZABC]:[01]\s*){3,6}$"));
static HOMED_FLAG: LazyLock<Option<Regex>> = LazyLock::new(|| pattern(r"([XYZABC]):([01])"));

/// Endstops G28.6: "X:1 Y:1 Z:1 ..." optionally followed by its acknowledgement.
pub fn parse_homed_report(text: &str) -> Option<Homed> {
    let trimmed = text.trim();
    let acknowledged = HOMED_ACK.as_ref()?.is_match(trimmed);
    let clean = HOMED_ACK_TAIL.as_ref()?.replace(trimmed, "");
    if !HOMED.as_ref()?.is_match(&clean) {
        return None;
    }
    let flags: Vec<(&str, &str)> = HOMED_FLAG
        .as_ref()?
        .captures_iter(&clean)
        .filter_map(|captures| Some((captures.get(1)?.as_str(), captures.get(2)?.as_str())))
        .collect();
    let axes: Vec<&str> = flags.iter().map(|(axis, _)| *axis).collect();
    let unique =
        axes.iter().enumerate().all(|(index, axis)| !axes.iter().take(index).any(|other| other == axis));
    if !unique || !["X", "Y", "Z"].iter().all(|axis| axes.contains(axis)) {
        return None;
    }
    Some(Homed { homed: flags.iter().all(|(_, value)| *value == "1"), acknowledged })
}

static PINS: LazyLock<Option<Regex>> = LazyLock::new(|| pattern(r"\s*pins-\s*"));
static HOMES: LazyLock<Option<Regex>> = LazyLock::new(|| pattern(r"^(?:[XYZABC]_(?:min|max):[01]\s*)+$"));
static HOME: LazyLock<Option<Regex>> = LazyLock::new(|| pattern(r"([XYZABC])_(min|max):([01])"));
static PROBE: LazyLock<Option<Regex>> = LazyLock::new(|| pattern(r"(?-u:\b)Probe:\s*([01])(?-u:\b)"));

fn switch_axis(name: &str) -> Option<SwitchAxis> {
    match name {
        "X" => Some(SwitchAxis::X),
        "Y" => Some(SwitchAxis::Y),
        "Z" => Some(SwitchAxis::Z),
        "A" => Some(SwitchAxis::A),
        "B" => Some(SwitchAxis::B),
        "C" => Some(SwitchAxis::C),
        _ => None,
    }
}

/// Endstops M119: each home switch by its axis and end, then the raw pins, then the probe input
/// ("X_max:0 Y_max:0 Z_max:0 A_min:1 pins- (XL)P0.24:0 … Probe: 0"); 1 reads closed. `at` is 0,
/// for the controller to date.
pub fn parse_switch_report(text: &str) -> Option<SwitchReport> {
    let mut parts = PINS.as_ref()?.split(text.trim());
    let homes_text = parts.next()?;
    let rest = parts.next()?;
    if !HOMES.as_ref()?.is_match(homes_text) {
        return None;
    }
    let homes = HOME
        .as_ref()?
        .captures_iter(homes_text)
        .filter_map(|captures| {
            Some(HomeSwitch {
                axis: switch_axis(captures.get(1)?.as_str())?,
                end: if captures.get(2)?.as_str() == "min" { SwitchEnd::Min } else { SwitchEnd::Max },
                closed: captures.get(3)?.as_str() == "1",
            })
        })
        .collect();
    let probe = PROBE.as_ref()?.captures(rest).and_then(|captures| Some(captures.get(1)?.as_str() == "1"));
    Some(SwitchReport { homes, probe, at: 0.0 })
}
