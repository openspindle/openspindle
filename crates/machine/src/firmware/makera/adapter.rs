//! The Makera adapter: the Z1's wire, its rules and its stored settings,
//! put together from the modules beside it.

use std::sync::{Arc, LazyLock};

use chrono::{Local, Offset, TimeZone};
use openspindle_machine_contract::anchors::{
    AnchorConfiguration, AnchorPosition, AnchorSource, MachineAnchor,
};
use openspindle_machine_contract::assists::{AssistKey, AssistMode, SetupAssists};
use openspindle_machine_contract::command_rules::{FirmwareRules, Identity};
use openspindle_machine_contract::commands::{ControlLimits, MachineCommand, MachineTravel, ProbeContact};
use openspindle_machine_contract::height_map::HeightMap;
use openspindle_machine_contract::job::PreparedProgram;
use openspindle_machine_contract::primitives::{COORDINATE_LIMIT, has_control_character, is_local_ipv4};
use openspindle_machine_contract::snapshot::{ConnectedDevice, ControlLayout, NetworkDevice};
use openspindle_machine_contract::switches::SwitchReport;
use openspindle_machine_contract::telemetry::{MachineState, Telemetry};
use regex::Regex;

use super::super::adapter::{
    AnchorWrite, AnchorsProtocol, AssistStep, Clock, ClockProtocol, CommandPlan, CompletionTracker,
    ConfigurationProtocol, ConfigurationSetting, Confirmation, DownloadProtocol, FirmwareAdapter,
    FirmwareInterpreter, HardwareFeatures, HeightMapProtocol, Homed, JobProtocol, OutboundFrame,
    ProgramError, ProtocolError, ReadinessProtocol, SettingStep, SwitchesProtocol, ToolSetterProtocol,
    TransferProtocol,
};
use super::codec::{encode_frame, frame_types};
use super::commands::{MakeraRules, plan_makera_command};
use super::completion::MakeraCompletion;
use super::configuration::{
    MAKERA_CONFIGURATION_PATH, MakeraConfigurationDownload, makera_settings, with_makera_setting,
};
use super::dialect::{changes_tool_before_spindle, prepare_makera_program};
use super::height_map::parse_makera_height_map;
use super::interpreter::MakeraInterpreter;
use super::lines::{parse_dropped_line, parse_file_size, parse_homed_report, parse_switch_report};
use super::status::MakeraToolSetter;
use super::transfer::MakeraTransfer;
use openspindle_nc::numbers::fixed;

fn command(payload: impl Into<String>) -> OutboundFrame {
    OutboundFrame::text(frame_types::COMMAND, payload)
}

fn regex(pattern: &str) -> Option<Regex> {
    Regex::new(pattern).ok()
}

/// Whether `pattern`, when it compiled, matches `text`.
fn matches(pattern: &LazyLock<Option<Regex>>, text: &str) -> bool {
    pattern.as_ref().is_some_and(|pattern| pattern.is_match(text))
}

/// How the machine reports an assist's mode.
type Reported = fn(&Telemetry) -> Option<bool>;

/// An assist's name in messages, the Telemetry field it is reported by, and its M331/M332
/// suffix.
fn assist(key: AssistKey) -> (&'static str, Reported, &'static str) {
    match key {
        AssistKey::Vacuum => ("vacuum", |telemetry| telemetry.vacuum_auto, ""),
        AssistKey::Blow => ("blow", |telemetry| telemetry.blowing_auto, ".1"),
        AssistKey::BedClean => ("bedClean", |telemetry| telemetry.bed_clean_auto, ".2"),
        AssistKey::AntiStatic => ("antiStatic", |telemetry| telemetry.anti_static, ".4"),
    }
}

/// Non-motion firmware modes. Explicit settings persist; nothing is restored automatically.
fn assist_plan(assists: Option<&SetupAssists>, telemetry: &Telemetry) -> Result<Vec<AssistStep>, String> {
    if telemetry.bed_clean_auto.is_none() {
        return Err(
            "The machine does not report its bed-clean mode; job completion cannot be verified.".into()
        );
    }
    let mut steps = vec![];
    for key in AssistKey::ALL {
        let mode = assists.map_or(AssistMode::Device, |assists| assists.get(key));
        if mode == AssistMode::Device {
            continue;
        }
        let (name, field, suffix) = assist(key);
        let Some(current) = field(telemetry) else {
            return Err(format!("The machine does not report the {name} assist mode."));
        };
        let enabled = mode == AssistMode::On;
        if current != enabled {
            steps.push(AssistStep {
                step: SettingStep {
                    frame: command(format!("M{}{suffix}", if enabled { 331 } else { 332 })),
                    applied: Box::new(move |after| field(after) == Some(enabled)),
                },
                key,
                enabled,
            });
        }
    }
    Ok(steps)
}

/// The firmware's "no tool" (T-1): the next M6 changes and measures whatever it names.
const FORGET_TOOL: &str = "M493.2 T-1";

struct MakeraJob;

impl JobProtocol for MakeraJob {
    /// Where Makera Studio keeps the programs it runs.
    fn path(&self, id: &str) -> String {
        format!("/sd/gcodes/openspindle-{id}.nc")
    }

    fn homed_query(&self) -> OutboundFrame {
        command("G28.6")
    }

    fn homed(&self, text: &str) -> Option<Homed> {
        parse_homed_report(text)
    }

    fn assist_plan(
        &self,
        assists: Option<&SetupAssists>,
        telemetry: &Telemetry,
    ) -> Result<Vec<AssistStep>, String> {
        assist_plan(assists, telemetry)
    }

    /// ATCHandler skips M6 for the tool it believes is loaded, so on a manual-change machine the
    /// program's first change would neither stop for the tool nor measure it at the tool sensor.
    /// Never with an automatic changer: it tracks the clamped tool, and with none set it picks
    /// the new one without dropping the old. Never before a spindle start, which halts without a
    /// cutting tool.
    fn tool_reset(
        &self,
        program: &PreparedProgram,
        identity: &Identity,
        telemetry: &Telemetry,
    ) -> Option<SettingStep> {
        let changes = match program.info.start {
            Some(start) => start.tool.is_some(),
            None => changes_tool_before_spindle(&program.text),
        };
        (!identity.atc && telemetry.tool != Some(-1.0) && changes).then(|| SettingStep {
            frame: command(FORGET_TOOL),
            applied: Box::new(|after| after.tool == Some(-1.0)),
        })
    }

    fn bed_clean(&self, telemetry: &Telemetry) -> Option<bool> {
        telemetry.bed_clean_auto
    }

    fn create_transfer(&self, bytes: Arc<[u8]>, md5: &str, path: &str) -> Box<dyn TransferProtocol> {
        Box::new(MakeraTransfer::new(bytes, md5, path))
    }

    /// As Makera Studio plays a file: the ESP32 streams it to the player, which asks for it by
    /// name. `play /sd/<file> -v` never started on a Z1 Pro. Without -v, played lines' replies
    /// go nowhere; alarms, halts and automation messages still report.
    fn play(&self, path: &str) -> OutboundFrame {
        command(format!("play {path}"))
    }

    fn played_file_size(&self, text: &str) -> Option<i64> {
        parse_file_size(text)
    }

    fn dropped_line(&self, text: &str) -> Option<u64> {
        parse_dropped_line(text)
    }

    fn create_completion(
        &self,
        program: &PreparedProgram,
        bed_clean: Option<bool>,
        now: Clock,
    ) -> Box<dyn CompletionTracker> {
        Box::new(MakeraCompletion::new(program, bed_clean, now))
    }
}

struct MakeraConfiguration;

impl ConfigurationProtocol for MakeraConfiguration {
    fn path(&self) -> &str {
        MAKERA_CONFIGURATION_PATH
    }

    fn read_admit(&self, telemetry: &Telemetry) -> Option<String> {
        let halted = matches!(telemetry.state, MachineState::Idle | MachineState::Alarm);
        (!halted || telemetry.job.is_some())
            .then(|| "The machine must be idle or halted with no active program.".into())
    }

    fn write_admit(&self, telemetry: &Telemetry) -> Option<String> {
        if telemetry.state != MachineState::Idle || telemetry.job.is_some() {
            return Some("The machine must be idle with no active program.".into());
        }
        if telemetry.spindle_on != Some(false) || telemetry.spindle_rpm != Some(0.0) {
            return Some("Stop the spindle before saving the machine configuration.".into());
        }
        None
    }

    fn create_download(&self) -> Box<dyn DownloadProtocol> {
        Box::new(MakeraConfigurationDownload::new())
    }

    fn create_upload(&self, bytes: Arc<[u8]>, md5: &str) -> Box<dyn TransferProtocol> {
        Box::new(MakeraTransfer::new(bytes, md5, MAKERA_CONFIGURATION_PATH))
    }

    fn settings(&self, content: &str) -> Vec<ConfigurationSetting> {
        makera_settings(content)
    }

    fn with_setting(&self, content: &str, setting: ConfigurationSetting) -> Result<String, String> {
        with_makera_setting(content, setting)
    }

    fn after_restart(&self) -> bool {
        true
    }
}

/// Anchor 1 is stored as a machine position, Anchor 2 as an offset from it.
const ANCHOR_KEYS: [&str; 4] = [
    "coordinate.anchor1_x",
    "coordinate.anchor1_y",
    "coordinate.anchor2_offset_x",
    "coordinate.anchor2_offset_y",
];
static ANCHOR_REPLY: LazyLock<Option<Regex>> = LazyLock::new(|| {
    regex(r"^(sd|cached): (coordinate\.anchor(?:1_[xy]|2_offset_[xy])) is (?:set to (.*)|not in config)$")
});
/// Configurator.cpp's answers to `config-set sd`: the value it wrote, or no room on its line.
static ANCHOR_SET_REPLY: LazyLock<Option<Regex>> = LazyLock::new(|| {
    regex(
        r"^sd: (coordinate\.anchor(?:1_[xy]|2_offset_[xy])) (?:has been set to (.*)|not enough space to overwrite existing key/value)$",
    )
});
static SETTING_NUMBER: LazyLock<Option<Regex>> =
    LazyLock::new(|| regex(r"^[+-]?(?:[0-9]+(?:\.[0-9]*)?|\.[0-9]+)(?:[eE][+-]?[0-9]+)?$"));
static TIME_REPLY: LazyLock<Option<Regex>> = LazyLock::new(|| regex(r"^time = (-?[0-9]{1,12})$"));

/// An anchor setting as it is written: to three decimals, a micrometre.
fn setting_text(value: f64) -> String {
    fixed(value, 3)
}

fn to_setting(value: f64) -> f64 {
    setting_text(value).parse().unwrap_or(value)
}

/// What the device sent past `text`'s length limit is not a reply of ours.
const REPLY_LIMIT: usize = 256;

fn too_long(text: &str) -> bool {
    text.encode_utf16().count() > REPLY_LIMIT
}

/// Anchor 1's position, then Anchor 2's offset from it, as the configuration keeps them.
fn anchor_values(anchors: &[AnchorPosition]) -> Result<Vec<f64>, String> {
    let first = anchors.iter().find(|anchor| anchor.id == "anchor-1");
    let second = anchors.iter().find(|anchor| anchor.id == "anchor-2");
    let (Some(first), Some(second)) = (first, second) else {
        return Err("A Makera machine stores two anchors: Anchor 1 and Anchor 2.".into());
    };
    if anchors.len() != 2 {
        return Err("A Makera machine stores two anchors: Anchor 1 and Anchor 2.".into());
    }
    let x = to_setting(first.x);
    let y = to_setting(first.y);
    let offsets = [to_setting(to_setting(second.x) - x), to_setting(to_setting(second.y) - y)];
    if offsets.iter().any(|offset| offset.abs() > COORDINATE_LIMIT) {
        return Err(format!("Anchor 2 must be within {COORDINATE_LIMIT} mm of Anchor 1 in X and Y."));
    }
    Ok(vec![x, y, offsets[0], offsets[1]])
}

/// What a reply to a `config-set` says about the value it stored, as `set_reply` matches it.
fn confirm_setting(
    text: &str,
    set_reply: &LazyLock<Option<Regex>>,
    key: &str,
    expected: &str,
) -> Option<Confirmation> {
    if too_long(text) {
        return None;
    }
    let reply = text.trim();
    if reply == "sd source does not exist" {
        return Some(Confirmation::Refused(
            "The machine has no saved configuration to store anchors in.".into(),
        ));
    }
    if reply.starts_with("Usage: config-set") {
        return Some(Confirmation::Refused("The machine did not take the anchor setting.".into()));
    }
    let captures = set_reply.as_ref()?.captures(reply)?;
    if captures.get(1).map(|matched| matched.as_str()) != Some(key) {
        return None;
    }
    // Group 2 is absent when the setting's line has no room for the value.
    let Some(stored) = captures.get(2).map(|matched| matched.as_str().trim()) else {
        return Some(Confirmation::Refused(format!("The machine has no room to store {key}.")));
    };
    Some(if stored == expected {
        Confirmation::Confirmed
    } else {
        Confirmation::Refused(format!("The machine stored {key} as {stored}."))
    })
}

struct MakeraAnchorWrite;

impl AnchorWrite for MakeraAnchorWrite {
    fn values(&self, anchors: &[AnchorPosition]) -> Result<Vec<f64>, String> {
        anchor_values(anchors)
    }

    fn command(&self, key: &str, value: f64) -> OutboundFrame {
        command(format!("config-set sd {key} {}", setting_text(value)))
    }

    fn confirm(&self, text: &str, key: &str, value: f64) -> Option<Confirmation> {
        confirm_setting(text, &ANCHOR_SET_REPLY, key, &setting_text(value))
    }

    /// Into the saved SD configuration, which reads verify; the firmware's own moves (tool
    /// changes, the tool setter) load it when the machine starts.
    fn after_restart(&self) -> bool {
        true
    }
}

struct MakeraAnchors;

impl AnchorsProtocol for MakeraAnchors {
    fn admit(&self, telemetry: &Telemetry) -> Option<String> {
        idle_admit(telemetry)
    }

    fn keys(&self) -> &[&'static str] {
        &ANCHOR_KEYS
    }

    /// Explicitly the persisted SD source; "cached" replies belong to other clients' reads.
    fn query(&self, key: &str) -> OutboundFrame {
        command(format!("config-get sd {key}"))
    }

    fn parse(&self, text: &str, key: &str) -> Option<Option<f64>> {
        if too_long(text) {
            return None;
        }
        let captures = ANCHOR_REPLY.as_ref()?.captures(text.trim())?;
        if captures.get(1).map(|matched| matched.as_str()) != Some("sd")
            || captures.get(2).map(|matched| matched.as_str()) != Some(key)
        {
            return None;
        }
        // Group 3 is absent for "is not in config".
        let value = captures.get(3).map(|matched| matched.as_str().trim()).unwrap_or("");
        if value.is_empty() || !matches(&SETTING_NUMBER, value) {
            return Some(None);
        }
        Some(
            value.parse::<f64>().ok().filter(|number| number.is_finite() && number.abs() <= COORDINATE_LIMIT),
        )
    }

    fn is_reply(&self, text: &str) -> bool {
        let text = text.trim();
        [&ANCHOR_REPLY, &ANCHOR_SET_REPLY].into_iter().any(|reply| matches(reply, text))
    }

    /// Setups keep positions relative to these ids, and so does the Z1 fixture machine definition's defaults.
    fn build(&self, values: &[f64], fetched_at: f64) -> AnchorConfiguration {
        let value = |index: usize| values.get(index).copied().unwrap_or(0.0);
        let (x, y, offset_x, offset_y) = (value(0), value(1), value(2), value(3));
        AnchorConfiguration {
            source: AnchorSource::FirmwareConfig,
            anchors: vec![
                MachineAnchor { id: "anchor-1".into(), name: "Anchor 1".into(), x, y },
                MachineAnchor {
                    id: "anchor-2".into(),
                    name: "Anchor 2".into(),
                    x: x + offset_x,
                    y: y + offset_y,
                },
            ],
            fetched_at,
        }
    }

    fn write(&self) -> Option<&dyn AnchorWrite> {
        Some(&MakeraAnchorWrite)
    }
}

fn idle_admit(telemetry: &Telemetry) -> Option<String> {
    (telemetry.state != MachineState::Idle || telemetry.job.is_some())
        .then(|| "The machine must be idle with no active program.".into())
}

struct MakeraHeightMap;

impl HeightMapProtocol for MakeraHeightMap {
    /// M375 without .1 would load the grid and enable compensation.
    fn query(&self) -> OutboundFrame {
        command("M375.1")
    }

    fn parse(&self, raw: &str, received_at: f64, device_id: &str) -> Result<HeightMap, String> {
        parse_makera_height_map(raw, received_at, device_id)
    }
}

struct MakeraSwitches;

impl SwitchesProtocol for MakeraSwitches {
    fn query(&self) -> OutboundFrame {
        command("M119")
    }

    /// Endstops answers in any state; a program's moves would race the reading.
    fn admit(&self, telemetry: &Telemetry) -> Option<String> {
        let halted = matches!(telemetry.state, MachineState::Idle | MachineState::Alarm);
        (telemetry.job.is_some() || !halted)
            .then(|| "The machine must be idle or halted with no active program.".into())
    }

    fn parse(&self, text: &str) -> Option<SwitchReport> {
        parse_switch_report(text)
    }
}

struct MakeraClock;

impl ClockProtocol for MakeraClock {
    fn admit(&self, telemetry: &Telemetry) -> Option<String> {
        idle_admit(telemetry)
    }

    /// SimpleShell::time_command prints "time = %ld"; given seconds, it sets the clock silently.
    fn query(&self) -> OutboundFrame {
        command("time")
    }

    fn parse(&self, text: &str) -> Option<f64> {
        let captures = TIME_REPLY.as_ref()?.captures(text.trim())?;
        captures.get(1)?.as_str().parse().ok()
    }

    fn set(&self, seconds: f64) -> OutboundFrame {
        command(format!("time {seconds}"))
    }

    /// get_fattime dates files with localtime() and no time zone, so the clock keeps local time
    /// (daylight saving included) counted as UTC, as Makera Studio and Carvera Controller set it.
    fn seconds(&self, now: f64) -> f64 {
        let offset = Local
            .timestamp_millis_opt(now as i64)
            .single()
            .map_or(0, |time| time.offset().fix().local_minus_utc());
        (now / 1000.0).floor() + f64::from(offset)
    }
}

/// The announcement a Z1 broadcasts for discovery (UDP 3333): name,ip,port,busy[,version].
fn parse_announcement(data: &[u8], sender: &str) -> Option<NetworkDevice> {
    if data.len() > 512 || !is_local_ipv4(sender) {
        return None;
    }
    let text = String::from_utf8_lossy(data);
    let fields: Vec<&str> = text.trim().split(',').map(str::trim).collect();
    if fields.len() != 4 && fields.len() != 5 {
        return None;
    }
    let (name, address, port, busy) = (fields[0], fields[1], fields[2], fields[3]);
    let version_ok = fields.get(4).is_none_or(|version| {
        (1..=64).contains(&version.len()) && version.bytes().all(|byte| (0x20..=0x7e).contains(&byte))
    });
    if name.is_empty()
        || name.encode_utf16().count() > 128
        || has_control_character(name)
        || !is_local_ipv4(address)
        || !(1..=5).contains(&port.len())
        || !port.bytes().all(|byte| byte.is_ascii_digit())
        || !["0", "1"].contains(&busy)
        || !version_ok
    {
        return None;
    }
    let port: u32 = port.parse().ok()?;
    let port = u16::try_from(port).ok().filter(|port| *port >= 1)?;
    // The sender is authoritative: an announcement cannot redirect a connection elsewhere.
    Some(NetworkDevice { name: name.to_owned(), host: sender.to_owned(), port, busy: busy == "1" })
}

/// The bridge may report the previous Idle state while the motion controller reboots: the
/// model reply itself must report Idle, then a newer ordinary Idle status with no program.
struct MakeraReadiness;

impl ReadinessProtocol for MakeraReadiness {
    fn query(&self) -> OutboundFrame {
        command("model")
    }

    fn ready(&self, reply_state: Option<MachineState>, status: Option<&Telemetry>) -> bool {
        reply_state == Some(MachineState::Idle)
            && status.is_none_or(|telemetry| telemetry.state == MachineState::Idle && telemetry.job.is_none())
    }
}

/// Application limits for jogging, spindle speed and overrides, not the machine's rating.
const LIMITS: ControlLimits = ControlLimits {
    jog_min_distance: 0.01,
    jog_max_distance: 10.0,
    jog_min_speed_scale: 0.01,
    // Up to the axes' max_rate: $J … F1, full speed, as Makera Studio's $J without F jogs.
    jog_max_speed_scale: 1.0,
    spindle_rpm_min: 1000.0,
    spindle_rpm_max: 10000.0,
    override_min: 50.0,
    override_max: 150.0,
    travel: Some(Z1_TRAVEL),
};

/// The Z1's and Z1 Pro's soft limits in machine coordinates: `soft_endstop.x_min`, `y_min` and
/// `z_min` in Makera's configurations, and -1 above, where Robot sets every axis's maximum.
const Z1_TRAVEL: MachineTravel = MachineTravel { min: [-206.0, -206.0, -102.0], max: [-1.0, -1.0, -1.0] };

pub struct MakeraAdapter;

impl FirmwareAdapter for MakeraAdapter {
    fn id(&self) -> &'static str {
        "makera"
    }

    fn default_port(&self) -> u16 {
        2222
    }

    fn discovery_port(&self) -> u16 {
        3333
    }

    fn parse_discovery(&self, data: &[u8], sender: &str) -> Option<NetworkDevice> {
        parse_announcement(data, sender)
    }

    fn create_interpreter(&self) -> Box<dyn FirmwareInterpreter> {
        Box::new(MakeraInterpreter::new())
    }

    fn encode(&self, frame: &OutboundFrame) -> Result<Vec<u8>, ProtocolError> {
        encode_frame(frame.kind, frame.payload.as_bytes()).map_err(|error| ProtocolError(error.0))
    }

    fn identity_query(&self) -> OutboundFrame {
        command("model")
    }

    fn status_query(&self) -> OutboundFrame {
        OutboundFrame::text(frame_types::CONTROL, "?")
    }

    fn diagnostics_query(&self) -> OutboundFrame {
        command("diagnose")
    }

    fn halt(&self) -> OutboundFrame {
        OutboundFrame::text(frame_types::CONTROL, "\u{18}")
    }

    /// A halt leaves the controller in Alarm, and its player aborted: P then is only the abort
    /// snapshot.
    fn halted(&self, telemetry: &Telemetry) -> bool {
        telemetry.state == MachineState::Alarm
    }

    /// SimpleShell's reset: "Rebooting machine in 3 seconds...".
    fn restart(&self) -> OutboundFrame {
        command("reset")
    }

    fn console_line(&self, line: &str) -> OutboundFrame {
        command(line)
    }

    fn features(&self, identity: &Identity, telemetry: Option<&Telemetry>) -> HardwareFeatures {
        HardwareFeatures {
            atc: identity.atc,
            camera: true,
            bed_clean: telemetry.is_some_and(|telemetry| telemetry.bed_clean_auto.is_some()),
        }
    }

    fn plan(&self, command: &MachineCommand, telemetry: &Telemetry) -> CommandPlan {
        plan_makera_command(command, telemetry)
    }

    fn probe_contact(&self, text: &str) -> Option<ProbeContact> {
        super::commands::probe_contact(text)
    }

    fn rules(&self) -> &dyn FirmwareRules {
        &MakeraRules
    }

    fn limits(&self) -> &ControlLimits {
        &LIMITS
    }

    /// The Z1 moves its bed in Y, and Y+ brings it towards whoever stands in front of it.
    fn control_layout(&self) -> ControlLayout {
        ControlLayout { y_positive_down: true }
    }

    fn prepare_program(&self, source: &str) -> Result<PreparedProgram, ProgramError> {
        prepare_makera_program(source)
    }

    fn start_program(&self, program: &PreparedProgram, line: u64) -> Result<PreparedProgram, ProgramError> {
        super::start::start_makera_program(program, line)
    }

    fn job(&self) -> &dyn JobProtocol {
        &MakeraJob
    }

    fn configuration(&self) -> Option<&dyn ConfigurationProtocol> {
        Some(&MakeraConfiguration)
    }

    fn anchors(&self) -> Option<&dyn AnchorsProtocol> {
        Some(&MakeraAnchors)
    }

    fn tool_setter(&self) -> Option<&dyn ToolSetterProtocol> {
        Some(&MakeraToolSetter)
    }

    fn height_map(&self) -> &dyn HeightMapProtocol {
        &MakeraHeightMap
    }

    fn switches(&self) -> Option<&dyn SwitchesProtocol> {
        Some(&MakeraSwitches)
    }

    fn clock(&self) -> Option<&dyn ClockProtocol> {
        Some(&MakeraClock)
    }

    fn readiness(&self) -> Option<&dyn ReadinessProtocol> {
        Some(&MakeraReadiness)
    }

    fn camera_url(&self, device: &ConnectedDevice) -> Option<String> {
        Some(format!("ws://{}:82/ws_video", device.host))
    }
}

/// The Makera adapter.
pub fn adapter() -> &'static dyn FirmwareAdapter {
    &MakeraAdapter
}
