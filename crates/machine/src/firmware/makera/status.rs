//! The Makera status, diagnose and model reports.
//!
//! `str::trim` and the patterns' Unicode `\s` differ from JavaScript's only outside ASCII (U+0085
//! and U+FEFF); device text is ASCII.

use std::collections::HashMap;
use std::sync::LazyLock;

use openspindle_machine_contract::command_rules::Identity;
use openspindle_machine_contract::snapshot::{MachineModel, ToolSetterReading};
use openspindle_machine_contract::telemetry::{JobProgress, MachineState, Position, Telemetry, Units};
use openspindle_nc::numbers::parse_number;
use regex::Regex;

use super::codec::frame_types;
use crate::firmware::adapter::{FirmwareDiagnostics, OutboundFrame, ToolSetterProtocol};

/// Diagnose reports older than this are not merged into status.
const DIAGNOSTICS_MAX_AGE_MS: f64 = 5000.0;
/// FuncSetting bit 2: automatic tool changer (Kernel.cpp, ATCHandler.cpp).
const ATC_FLAG: i32 = 1 << 2;
/// `Number.MAX_SAFE_INTEGER`.
const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;

/// Switch state from the diagnose report, which status merges while it is recent.
pub type Diagnostics = FirmwareDiagnostics;

/// A report from a machine, or from a model this adapter does not support.
#[derive(Debug, Clone, PartialEq)]
pub enum Reported<T> {
    Supported(T),
    Unsupported,
}

/// What a status report says: the machine's state, and the machine.
#[derive(Debug, Clone, PartialEq)]
pub struct Status {
    pub telemetry: Telemetry,
    pub identity: Identity,
}

/// ASCII digits only; empty text is too.
fn digits(text: &str) -> bool {
    text.bytes().all(|byte| byte.is_ascii_digit())
}

/// `[+-]?(?:\d+\.?\d*|\.\d+)`: a decimal without exponent.
fn plain_decimal(text: &str) -> bool {
    let unsigned = text.strip_prefix(['+', '-']).unwrap_or(text);
    let (whole, fraction) = unsigned.split_once('.').unwrap_or((unsigned, ""));
    digits(whole) && digits(fraction) && !(whole.is_empty() && fraction.is_empty())
}

/// A number as a 32-bit integer, its whole part wrapped: what bitwise operators take.
fn to_int32(value: f64) -> i32 {
    if !value.is_finite() {
        return 0;
    }
    let wrapped = value.trunc().rem_euclid(4_294_967_296.0);
    wrapped as u32 as i32
}

fn numeric(value: Option<&str>) -> Option<f64> {
    let value = value?;
    if !plain_decimal(value.trim()) {
        return None;
    }
    let number = parse_number(value);
    number.is_finite().then_some(number)
}

fn is_safe_integer(number: f64) -> bool {
    number.fract() == 0.0 && number.abs() <= MAX_SAFE_INTEGER
}

/// A field Kernel.cpp prints as an integer (`%d`, `%lu`): a safe integer, as the machine contract
/// takes tool numbers and lines, else None. One decimal value there would make every snapshot
/// that carries it invalid.
fn integer(value: Option<&str>) -> Option<f64> {
    numeric(value).filter(|number| is_safe_integer(*number))
}

fn flag(value: Option<&str>) -> Option<bool> {
    match value?.trim() {
        "1" => Some(true),
        "0" => Some(false),
        _ => None,
    }
}

/// A report's `|`-separated parts, and the comma-separated values of those that are `key:values`.
struct Fields<'a> {
    parts: Vec<&'a str>,
    values: HashMap<&'a str, Vec<&'a str>>,
}

impl<'a> Fields<'a> {
    fn get(&self, key: &str) -> Option<&[&'a str]> {
        self.values.get(key).map(Vec::as_slice)
    }

    fn at(&self, key: &str, index: usize) -> Option<&'a str> {
        self.get(key).and_then(|values| values.get(index).copied())
    }

    fn count(&self, key: &str) -> Option<usize> {
        self.get(key).map(<[&str]>::len)
    }
}

fn fields(payload: &str, open: char, close: char) -> Option<Fields<'_>> {
    let text = payload.trim();
    if text.encode_utf16().count() > 512
        || !text.starts_with(open)
        || !text.ends_with(close)
        || text.len() < 2
        || text.contains(['\r', '\n'])
    {
        return None;
    }
    // Both brackets are ASCII.
    let parts: Vec<&str> = text.get(1..text.len() - 1)?.split('|').collect();
    let mut values = HashMap::new();
    for part in &parts {
        let Some((key, rest)) = part.split_once(':') else { continue };
        if values.insert(key, rest.split(',').collect()).is_some() {
            return None;
        }
    }
    Some(Fields { parts, values })
}

fn position(values: Option<&[&str]>, scale: f64) -> Option<Position> {
    let values = values?;
    if values.len() < 3 || values.len() > 5 {
        return None;
    }
    let value = |index: usize| numeric(values.get(index).copied());
    Some(Position {
        x: value(0)? * scale,
        y: value(1)? * scale,
        z: value(2)? * scale,
        a: value(3),
        b: value(4),
    })
}

/// Work offset in machine coordinates. Robot.cpp mcs2wcs reports WPos as MPos less the work
/// offset, plus G92, less the tool offset, of which T carries Z. In laser mode the tool offset
/// holds the laser's X and Y too, which the status leaves out; without a laser module (no L)
/// there is none.
fn work_origin(
    machine: Option<&Position>,
    work: Option<&Position>,
    tool_offset: Option<f64>,
    laser_mode: Option<bool>,
) -> Option<Position> {
    let (machine, work, tool_offset) = (machine?, work?, tool_offset?);
    if laser_mode == Some(true) {
        return None;
    }
    let angle = |m: Option<f64>, w: Option<f64>| Some(m? - w?);
    Some(Position {
        x: machine.x - work.x,
        y: machine.y - work.y,
        z: machine.z - work.z - tool_offset,
        a: angle(machine.a, work.a),
        b: angle(machine.b, work.b),
    })
}

/// The model a controller's model number names.
pub fn model_by_id(id: f64) -> Option<MachineModel> {
    if id == 3.0 {
        Some("Z1".to_owned())
    } else if id == 4.0 {
        Some("Z1 Pro".to_owned())
    } else {
        None
    }
}

fn state_named(name: &str) -> Option<MachineState> {
    MachineState::ALL.into_iter().find(|state| state.name() == name)
}

/// Kernel.cpp get_query_string. C carries model, FuncSetting, inch and absolute
/// modes; MPos/WPos/F follow the unit mode. Returns None for anything else.
pub fn parse_status(
    payload: &str,
    received_at: f64,
    diagnostics: Option<&Diagnostics>,
) -> Option<Reported<Status>> {
    let f = fields(payload, '<', '>')?;
    let state = state_named(f.parts.first()?)?;
    let c = f.get("C")?;
    let inch = flag(c.get(2).copied())?;
    let absolute = flag(c.get(3).copied())?;
    let func_setting = integer(c.get(1).copied())?;
    if c.len() != 4 {
        return None;
    }
    let Some(model) = model_by_id(parse_number(c.first().copied().unwrap_or_default())) else {
        return Some(Reported::Unsupported);
    };
    let scale = if inch { 25.4 } else { 1.0 };
    let n = |key: &str, index: usize| numeric(f.at(key, index));
    let scaled = |key: &str, index: usize| n(key, index).map(|value| value * scale);
    let diagnostic =
        diagnostics.filter(|diagnostics| received_at - diagnostics.received_at <= DIAGNOSTICS_MAX_AGE_MS);
    let s_count = f.count("S");
    // Z1 appends blowing, bed-clean, reserved and anti-static modes after zero, one or two temperatures.
    let assists = f
        .get("S")
        .filter(|values| (8..=10).contains(&values.len()))
        .and_then(|values| values.get(values.len() - 4..))
        .filter(|tail| tail.iter().all(|&value| flag(Some(value)).is_some()) && tail.get(2) == Some(&"0"));
    let assist = |index: usize| flag(assists.and_then(|tail| tail.get(index).copied()));
    let job = f.get("P").filter(|progress| progress.len() == 3).and_then(|progress| {
        let value = |index: usize| numeric(progress.get(index).copied());
        let (line, percent, elapsed) = (value(0)?, value(1)?, value(2)?);
        (line >= 0.0 && is_safe_integer(line) && (0.0..=100.0).contains(&percent) && elapsed >= 0.0)
            .then_some(JobProgress { line: line as u64, percent, elapsed_seconds: elapsed })
    });
    // Manual tool-change machines append the requested tool: T:active,offset,target.
    let manual_tool = f.count("T") == Some(3);
    let machine = position(f.get("MPos"), scale);
    let work = position(f.get("WPos"), scale);
    // Kernel.cpp prints the tool offset in millimetres whatever the unit mode.
    let tool_offset = n("T", 1);
    let laser_mode = flag(f.at("L", 0));
    let temperatures = s_count == Some(10);
    let telemetry = Telemetry {
        received_at,
        state,
        units: if inch { Units::In } else { Units::Mm },
        absolute,
        work_origin: work_origin(machine.as_ref(), work.as_ref(), tool_offset, laser_mode),
        machine,
        work,
        feed: scaled("F", 0),
        requested_feed: scaled("F", 1),
        feed_override: n("F", 2),
        spindle_rpm: n("S", 0),
        spindle_target_rpm: n("S", 1),
        spindle_override: n("S", 2),
        spindle_on: diagnostic.and_then(|d| d.spindle_on),
        spindle_temperature: if temperatures { n("S", 4) } else { None },
        controller_temperature: if temperatures { n("S", 5) } else { None },
        // Kernel.cpp prints tool numbers as integers ("T:%d,%1.3f,%d").
        tool: integer(f.at("T", 0)),
        tool_offset,
        requested_tool: if manual_tool { integer(f.at("T", 2)) } else { None },
        laser_mode,
        vacuum_auto: flag(f.at("S", 3)),
        blowing_auto: assist(0),
        bed_clean_auto: assist(1),
        anti_static: assist(3),
        light_on: diagnostic.and_then(|d| d.light_on),
        beep_on: diagnostic.and_then(|d| d.beep_on),
        vacuum_on: diagnostic.and_then(|d| d.vacuum_on),
        vacuum_power: diagnostic.and_then(|d| d.vacuum_power),
        spindle_air_on: diagnostic.and_then(|d| d.spindle_air_on),
        spindle_air_power: diagnostic.and_then(|d| d.spindle_air_power),
        job,
        alarm: integer(f.at("H", 0)),
        estop: diagnostic.and_then(|d| d.estop),
        compensation: n("O", 0),
    };
    let identity = Identity { model, atc: to_int32(func_setting) & ATC_FLAG != 0 };
    Some(Reported::Supported(Status { telemetry, identity }))
}

/// SimpleShell diagnose (0x82); G carries light, beep, extend-in, vacuum and its power, F the
/// spindle fan (the spindle air) and its power.
pub fn parse_diagnostics(payload: &str, received_at: f64) -> Option<Diagnostics> {
    let f = fields(payload, '{', '}')?;
    if f.values.is_empty() {
        return None;
    }
    Some(Diagnostics {
        received_at,
        spindle_on: flag(f.at("S", 0)),
        light_on: flag(f.at("G", 0)),
        beep_on: flag(f.at("G", 1)),
        vacuum_on: flag(f.at("G", 3)),
        vacuum_power: numeric(f.at("G", 4)),
        spindle_air_on: flag(f.at("F", 0)),
        spindle_air_power: numeric(f.at("F", 1)),
        estop: flag(f.at("I", 0)),
    })
}

static MODEL_LINE: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"^model\s*=\s*([^,]+),\s*([0-9]+),\s*([0-9]+)").ok());
static MODEL_NAME: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"(?i)^Z1(?:\s?Pro)?$").ok());
static MODEL_STATE: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"^model\s*=\s*[^,]+,\s*[0-9]+,\s*[0-9]+,\s*[0-9]+,\s*([A-Za-z]+)$").ok());

/// SimpleShell model_command: "model = Z1, 3, <FuncSetting>, <probe>, <state>".
pub fn parse_model_line(line: &str) -> Option<Reported<Identity>> {
    let captures = MODEL_LINE.as_ref()?.captures(line.trim())?;
    let group = |index: usize| captures.get(index).map_or("", |group| group.as_str());
    let name_ok = MODEL_NAME.as_ref().is_some_and(|pattern| pattern.is_match(group(1).trim()));
    match model_by_id(parse_number(group(2))) {
        Some(model) if name_ok => Some(Reported::Supported(Identity {
            model,
            atc: to_int32(parse_number(group(3))) & ATC_FLAG != 0,
        })),
        _ => Some(Reported::Unsupported),
    }
}

/// Only the complete model response carries evidence of the controller's current state.
pub fn parse_model_state(line: &str) -> Option<MachineState> {
    let captures = MODEL_STATE.as_ref()?.captures(line.trim())?;
    state_named(captures.get(1)?.as_str())
}

static TOOL_SETTER_LINE: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r"^tool:\s*(-?[0-9]+)\s+ref:\s*(\S+)\s+cur:\s*(\S+)\s+offset:\s*(\S+)$").ok()
});

/// ATCHandler's M499: "tool:%d ref:%1.3f cur:%1.3f offset:%1.3f", the tool in the spindle, the
/// machine Z at which the reference tool (the tool work Z was last set with) and the tool in
/// the spindle met the tool setter, and their difference, in millimetres whatever the unit mode.
/// The firmware starts both at 0, the top of Z's travel, until a tool is measured, so a current
/// Z that is not below 0 is no measurement. None for other lines.
pub fn parse_tool_setter_line(line: &str, read_at: f64) -> Option<Result<ToolSetterReading, String>> {
    let captures = TOOL_SETTER_LINE.as_ref()?.captures(line.trim())?;
    let group = |index: usize| captures.get(index).map(|group| group.as_str());
    let tool = integer(group(1))?;
    let (reference_z, current_z, offset) = (numeric(group(2))?, numeric(group(3))?, numeric(group(4))?);
    if current_z >= 0.0 {
        return Some(Err("The machine has not measured the tool in its spindle on the tool setter.".into()));
    }
    Some(Ok(ToolSetterReading { tool: tool as i64, reference_z, current_z, offset, read_at }))
}

/// The tool setter's reading (M499), which moves nothing.
pub struct MakeraToolSetter;

impl ToolSetterProtocol for MakeraToolSetter {
    /// While a program runs its reply would come between the program's own lines.
    fn admit(&self, telemetry: &Telemetry) -> Option<String> {
        (telemetry.state != MachineState::Idle || telemetry.job.is_some())
            .then(|| "The machine must be idle with no active program.".into())
    }

    fn query(&self) -> OutboundFrame {
        OutboundFrame::text(frame_types::COMMAND, "M499")
    }

    fn parse(&self, text: &str, read_at: f64) -> Option<Result<ToolSetterReading, String>> {
        parse_tool_setter_line(text, read_at)
    }
}
