//! What the controller needs from a machine's firmware: how its stream is
//! read, how a command or a program goes on the wire, what proves it took effect, and the
//! optional capabilities (configuration, anchors, switches, clock) a machine may have. The core
//! holds no firmware specifics; supporting another controller family is a new adapter.

use std::sync::Arc;

use openspindle_machine_contract::anchors::{AnchorConfiguration, AnchorPosition};
use openspindle_machine_contract::assists::{AssistKey, SetupAssists};
use openspindle_machine_contract::command_rules::{FirmwareRules, Identity};
use openspindle_machine_contract::commands::{ControlLimits, MachineCommand, ProbeContact};
use openspindle_machine_contract::configuration::PictureSize;
use openspindle_machine_contract::height_map::HeightMap;
use openspindle_machine_contract::job::{
    JobFault, JobMeasurement, JobPhase, JobWait, PrepareResult, PreparedProgram,
};
use openspindle_machine_contract::snapshot::{
    ConnectedDevice, ControlLayout, MachineFeatures, NetworkDevice, ToolSetterReading,
};
use openspindle_machine_contract::switches::SwitchReport;
use openspindle_machine_contract::telemetry::{JobProgress, MachineState, Telemetry};

/// A frame the machine sent: its type, and its payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InboundFrame {
    pub kind: u8,
    pub payload: Vec<u8>,
}

/// What a frame to the machine carries: bytes, or text it encodes as UTF-8.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Payload {
    Bytes(Vec<u8>),
    Text(String),
}

impl Payload {
    pub fn as_bytes(&self) -> &[u8] {
        match self {
            Self::Bytes(bytes) => bytes,
            Self::Text(text) => text.as_bytes(),
        }
    }
}

/// A frame for the machine: its type, and its payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutboundFrame {
    pub kind: u8,
    pub payload: Payload,
}

impl OutboundFrame {
    pub fn text(kind: u8, text: impl Into<String>) -> Self {
        Self { kind, payload: Payload::Text(text.into()) }
    }

    pub fn bytes(kind: u8, bytes: Vec<u8>) -> Self {
        Self { kind, payload: Payload::Bytes(bytes) }
    }
}

/// How the core treats a text line, independent of which operation is waiting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LineKind {
    /// Command acknowledgement. While a program streams these belong to played lines.
    Ack,
    /// An error report from a command or a played line.
    Error,
    /// A console command refused (for example "Not suspended").
    Rejection,
    Alarm,
    /// Controller halted, or playback aborted by a halt.
    Halt,
    /// Playback aborted without a halt.
    Abort,
    /// Tool-change or bed-cleaning automation finished.
    AutomationDone,
    /// Probing or file failure while a program plays.
    JobFault,
    Info,
}

impl LineKind {
    /// Whether it reports a failure of whatever the machine was just asked to do.
    pub fn is_failure(self) -> bool {
        matches!(
            self,
            Self::Error | Self::Rejection | Self::Alarm | Self::Halt | Self::Abort | Self::JobFault
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub text: String,
    pub kind: LineKind,
}

/// Device text quoted in a user-facing message.
pub fn excerpt(text: &str) -> String {
    if text.chars().count() > 240 {
        let mut short: String = text.chars().take(239).collect();
        short.push('…');
        short
    } else {
        text.to_owned()
    }
}

/// Switch state, which arrives on the diagnostic channel separately from ordinary status.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FirmwareDiagnostics {
    pub received_at: f64,
    pub spindle_on: Option<bool>,
    pub light_on: Option<bool>,
    pub beep_on: Option<bool>,
    pub vacuum_on: Option<bool>,
    pub vacuum_power: Option<f64>,
    pub spindle_air_on: Option<bool>,
    pub spindle_air_power: Option<f64>,
    pub estop: Option<bool>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum FirmwareEvent {
    Status {
        telemetry: Box<Telemetry>,
        /// Status frames identify the machine on every report.
        identity: Identity,
        /// The report as the device sent it, for the protocol trace.
        raw: String,
    },
    Diagnostics {
        telemetry: FirmwareDiagnostics,
        raw: String,
    },
    Identity {
        identity: Identity,
        /// State reported by the model command itself, independent of bridge status.
        state: Option<MachineState>,
    },
    Line(Line),
    /// Configuration text (a separate channel from command replies).
    ConfigLine(String),
    ConfigError,
    Transfer(InboundFrame),
}

/// The stream is corrupt; the session closes.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct ProtocolError(pub String);

/// A program the dialect cannot transfer as-is.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct ProgramError {
    pub message: String,
    pub line: Option<u64>,
}

impl ProgramError {
    pub fn new(message: impl Into<String>, line: Option<u64>) -> Self {
        Self { message: message.into(), line }
    }
}

/// A transfer the device answered out of turn, or with a file that is not the one sent.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct TransferError(pub String);

/// Per-connection decoder: frames, text assembly and diagnostics merging.
pub trait FirmwareInterpreter: Send {
    fn push(&mut self, chunk: &[u8], now: f64) -> Result<Vec<FirmwareEvent>, ProtocolError>;
}

/// The normalized program the firmware would execute, or why it refuses it.
pub fn prepare_result(adapter: &dyn FirmwareAdapter, source: &str) -> PrepareResult {
    match adapter.prepare_program(source) {
        Ok(program) => PrepareResult::prepared(program),
        Err(error) => PrepareResult::refused(error.message, error.line),
    }
}

/// A prepared program as the firmware would play it from `line`, or why it refuses. A program it
/// refused stays refused.
pub fn start_result(adapter: &dyn FirmwareAdapter, prepared: &PrepareResult, line: u64) -> PrepareResult {
    let PrepareResult::Prepared { program, .. } = prepared else { return prepared.clone() };
    match adapter.start_program(program, line) {
        Ok(program) => PrepareResult::prepared(program),
        Err(error) => PrepareResult::refused(error.message, error.line),
    }
}

/// The telemetry post-condition that proves a command took effect: after, before.
pub type Verify = Box<dyn Fn(&Telemetry, &Telemetry) -> bool + Send + Sync>;

pub struct CommandPlan {
    pub frame: OutboundFrame,
    /// Lines sent after `frame`, in order, each once the one before it is acknowledged (at once
    /// when acknowledgements are not awaited): a firmware that takes one move per line.
    pub then: Vec<OutboundFrame>,
    /// The firmware answers with an acknowledgement line (never trusted while a program streams).
    pub acknowledged: bool,
    pub timeout_ms: u64,
    /// Unverified motion leaves the machine state unknown; the session closes.
    pub motion: bool,
    /// Homing starts from Alarm: Alarm before the acknowledgement is not a failure.
    pub starts_from_alarm: bool,
    pub verify: Verify,
}

/// A setting sent before play: acknowledged, then confirmed by a newer status.
pub struct SettingStep {
    pub frame: OutboundFrame,
    pub applied: Box<dyn Fn(&Telemetry) -> bool + Send + Sync>,
}

pub struct AssistStep {
    pub step: SettingStep,
    pub key: AssistKey,
    pub enabled: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferStage {
    Upload,
    Readback,
    Done,
}

/// Upload and readback of one program file; pure bookkeeping, the runner owns timing.
pub trait TransferProtocol: Send {
    fn total_bytes(&self) -> u64;
    fn uploaded_bytes(&self) -> u64;
    fn verified_bytes(&self) -> u64;
    fn stage(&self) -> TransferStage;
    /// Done, and the device acknowledged the end: its file is closed and another may follow.
    fn finished(&self) -> bool;
    fn start(&mut self) -> Vec<OutboundFrame>;
    /// Frames to send.
    fn receive(&mut self, frame: &InboundFrame) -> Result<Vec<OutboundFrame>, TransferError>;
    /// Frames that abandon an in-flight transfer.
    fn cancel(&mut self) -> Vec<OutboundFrame>;
    /// Frames to send when the device has answered nothing for a while; none to keep waiting.
    fn stalled(&mut self) -> Vec<OutboundFrame> {
        vec![]
    }
}

/// Download of one bounded configuration file; the runner verifies its digest and text.
pub trait DownloadProtocol: Send {
    /// The device acknowledged the end and closed the file.
    fn finished(&self) -> bool;
    /// Complete only after the download has finished; empty before.
    fn bytes(&self) -> &[u8];
    /// A checksum advertised by the device, or None when it reports a placeholder.
    fn md5(&self) -> Option<&str>;
    fn start(&mut self) -> Vec<OutboundFrame>;
    fn receive(&mut self, frame: &InboundFrame) -> Result<Vec<OutboundFrame>, TransferError>;
    fn cancel(&mut self) -> Vec<OutboundFrame>;
}

#[derive(Debug, Clone, PartialEq)]
pub struct CompletionUpdate {
    pub phase: JobPhase,
    pub progress: Option<JobProgress>,
    /// The line after the last program pause the job resumed from (`JobState.resumed_line`).
    pub resumed_line: Option<u64>,
    pub wait: Option<JobWait>,
    pub faults: Vec<JobFault>,
    pub measurements: Vec<JobMeasurement>,
    pub overdue: bool,
    pub error: Option<String>,
    /// The file playing is about to end: status is polled fast so its end is not missed.
    pub near_end: bool,
}

/// Milliseconds since the epoch, as the controller's clock reads it.
pub type Clock = Arc<dyn Fn() -> f64 + Send + Sync>;

/// Decides when a streaming program has actually finished; never from a rounded percentage
/// alone.
pub trait CompletionTracker: Send {
    fn update(&self) -> &CompletionUpdate;
    fn status(&mut self, telemetry: &Telemetry) -> &CompletionUpdate;
    fn line(&mut self, line: &Line, telemetry: Option<&Telemetry>) -> &CompletionUpdate;
    fn pause_requested(&mut self);
    fn stop_requested(&mut self);
    /// The connection dropped: a program seen playing goes on and is followed again from the next
    /// status, as Reconnecting; one not yet seen playing is lost.
    fn disconnected(&mut self) -> &CompletionUpdate;
    /// Nothing will follow the program any more: the job ends as lost.
    fn abandoned(&mut self) -> &CompletionUpdate;
    fn tick(&mut self, now: f64) -> &CompletionUpdate;
    /// A program stream exists: acknowledgements belong to played lines.
    fn streaming(&self) -> bool;
}

/// The homed report, which may carry its acknowledgement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Homed {
    pub homed: bool,
    pub acknowledged: bool,
}

pub trait JobProtocol: Send + Sync {
    fn path(&self, id: &str) -> String;
    fn homed_query(&self) -> OutboundFrame;
    /// Parses the homed report; None for other text.
    fn homed(&self, text: &str) -> Option<Homed>;
    /// Fails where the machine does not report a mode the plan needs.
    fn assist_plan(
        &self,
        assists: Option<&SetupAssists>,
        telemetry: &Telemetry,
    ) -> Result<Vec<AssistStep>, String>;
    /// Sent just before play so the program's first tool change stops for the tool and measures
    /// it, where the firmware would skip a change to the tool it believes is loaded; None when
    /// nothing needs forgetting.
    fn tool_reset(
        &self,
        program: &PreparedProgram,
        identity: &Identity,
        telemetry: &Telemetry,
    ) -> Option<SettingStep>;
    fn bed_clean(&self, telemetry: &Telemetry) -> Option<bool>;
    fn create_transfer(&self, bytes: Arc<[u8]>, md5: &str, path: &str) -> Box<dyn TransferProtocol>;
    fn play(&self, path: &str) -> OutboundFrame;
    /// The size of the file a play was given, from the line the machine reports it with; None
    /// for other text. Where a play names its file only by a checksum, the size tells whether
    /// the file sent is the one playing.
    fn played_file_size(&self, text: &str) -> Option<i64>;
    /// The line of a playing file the machine reports leaving out, from the line it reports it
    /// with; None for other text. The machine no longer runs the program sent.
    fn dropped_line(&self, text: &str) -> Option<u64>;
    fn create_completion(
        &self,
        program: &PreparedProgram,
        bed_clean: Option<bool>,
        now: Clock,
    ) -> Box<dyn CompletionTracker>;
}

/// A fixed firmware configuration file, downloaded and fully verified after a save.
pub trait ConfigurationProtocol: Send + Sync {
    fn path(&self) -> &str;
    fn read_admit(&self, telemetry: &Telemetry) -> Option<String>;
    fn write_admit(&self, telemetry: &Telemetry) -> Option<String>;
    fn create_download(&self) -> Box<dyn DownloadProtocol>;
    fn create_upload(&self, bytes: Arc<[u8]>, md5: &str) -> Box<dyn TransferProtocol>;
    /// The settings the file sets, each once, of those this firmware reads.
    fn settings(&self, content: &str) -> Vec<ConfigurationSetting>;
    /// The file with one setting changed and the rest of it kept; fails where the file sets it
    /// more than once, or for a value the machine has not.
    fn with_setting(&self, content: &str, setting: ConfigurationSetting) -> Result<String, String>;
    fn after_restart(&self) -> bool;
}

/// A setting in the configuration file that is read and changed on its own, besides editing
/// the whole file, with its value.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ConfigurationSetting {
    /// The vacuum's default power, percent, including values outside the editable range.
    VacuumDefaultPower(f64),
    /// The size of the camera's stream.
    CameraPicture(PictureSize),
}

/// What a machine's reply says about a value it was asked to store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Confirmation {
    Confirmed,
    /// Why the machine refused it.
    Refused(String),
}

/// Stores anchors in the machine's configuration, one value per key. Reading the keys again
/// verifies what it stores.
pub trait AnchorWrite: Send + Sync {
    /// The values of the keys, in order, that store these positions, as the configuration keeps
    /// them; fails for positions of other anchors than the machine's own.
    fn values(&self, anchors: &[AnchorPosition]) -> Result<Vec<f64>, String>;
    fn command(&self, key: &str, value: f64) -> OutboundFrame;
    /// Whether `text` confirms `key` holds `value`, or why not; None for unrelated text.
    fn confirm(&self, text: &str, key: &str, value: f64) -> Option<Confirmation>;
    /// The machine's own moves use stored anchors as it loaded them when it started.
    fn after_restart(&self) -> bool;
}

/// Reads the anchors the machine stores, one configuration value per key.
pub trait AnchorsProtocol: Send + Sync {
    /// Machine-state preconditions for reading them, or None.
    fn admit(&self, telemetry: &Telemetry) -> Option<String>;
    fn keys(&self) -> &[&'static str];
    fn query(&self, key: &str) -> OutboundFrame;
    /// The value for `key`: Some(None) when unset or invalid, None for unrelated text.
    fn parse(&self, text: &str, key: &str) -> Option<Option<f64>>;
    /// A keyed reply from any anchor read or write (delayed replies are swallowed).
    fn is_reply(&self, text: &str) -> bool;
    /// The anchors from the values of the keys, in order, with ids that never change.
    fn build(&self, values: &[f64], fetched_at: f64) -> AnchorConfiguration;
    /// None when they cannot be changed.
    fn write(&self) -> Option<&dyn AnchorWrite>;
}

pub trait HeightMapProtocol: Send + Sync {
    fn query(&self) -> OutboundFrame;
    fn parse(&self, raw: &str, received_at: f64, device_id: &str) -> Result<HeightMap, String>;
}

/// Reads the machine's switches, as diagnosis inspects them.
pub trait SwitchesProtocol: Send + Sync {
    fn query(&self) -> OutboundFrame;
    fn admit(&self, telemetry: &Telemetry) -> Option<String>;
    /// What a line reports of the switches, `at` 0 for the controller to date; None for
    /// unrelated text.
    fn parse(&self, text: &str) -> Option<SwitchReport>;
}

/// What proves the machine ready for a command sent without the user, after a boot.
pub trait ReadinessProtocol: Send + Sync {
    /// The read-only query asked again until readiness is proved; never the command.
    fn query(&self) -> OutboundFrame;
    /// Ready on what the session holds: the state its reply to `query` reported, and, when
    /// given, a status newer than the query.
    fn ready(&self, reply_state: Option<MachineState>, status: Option<&Telemetry>) -> bool;
}

/// The machine's clock, which dates the files it writes, set when connecting finds it off.
pub trait ClockProtocol: Send + Sync {
    /// Machine-state preconditions for reading and setting it, or None.
    fn admit(&self, telemetry: &Telemetry) -> Option<String>;
    fn query(&self) -> OutboundFrame;
    /// The clock's seconds from the line reporting them; None for other text.
    fn parse(&self, text: &str) -> Option<f64>;
    /// Sets the clock; the machine answers nothing.
    fn set(&self, seconds: f64) -> OutboundFrame;
    /// What the clock reads at `now` (milliseconds since the epoch) when it is right.
    fn seconds(&self, now: f64) -> f64;
}

/// What the machine's tool setter measured for its tools (`ToolSetterReading`), read with a
/// query that moves nothing: once the anchors are read on connecting, and again when the tool
/// it reports changes.
pub trait ToolSetterProtocol: Send + Sync {
    /// Machine-state preconditions for reading it, or None.
    fn admit(&self, telemetry: &Telemetry) -> Option<String>;
    fn query(&self) -> OutboundFrame;
    /// The reading in the line reporting it, read at `read_at`, or why that line holds none
    /// (no tool measured); None for other text.
    fn parse(&self, text: &str, read_at: f64) -> Option<Result<ToolSetterReading, String>>;
}

/// What the machine has besides its stored settings, which follow from its capabilities.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HardwareFeatures {
    pub atc: bool,
    pub camera: bool,
    pub bed_clean: bool,
}

impl HardwareFeatures {
    pub fn with(self, anchors: bool, configuration: bool) -> MachineFeatures {
        MachineFeatures {
            atc: self.atc,
            camera: self.camera,
            bed_clean: self.bed_clean,
            anchors,
            configuration,
        }
    }
}

pub trait FirmwareAdapter: Send + Sync {
    fn id(&self) -> &'static str;
    fn default_port(&self) -> u16;
    fn discovery_port(&self) -> u16;
    /// A device from a discovery broadcast `sender` sent; None for other data.
    fn parse_discovery(&self, data: &[u8], sender: &str) -> Option<NetworkDevice>;
    fn create_interpreter(&self) -> Box<dyn FirmwareInterpreter>;
    /// Fails for a frame the wire cannot carry, such as a payload over its limit.
    fn encode(&self, frame: &OutboundFrame) -> Result<Vec<u8>, ProtocolError>;
    fn identity_query(&self) -> OutboundFrame;
    fn status_query(&self) -> OutboundFrame;
    fn diagnostics_query(&self) -> OutboundFrame;
    fn halt(&self) -> OutboundFrame;
    /// Whether the machine has halted, as its firmware shows it: what proves a Stop took, and a
    /// player position it reports then is not a program streaming.
    fn halted(&self, telemetry: &Telemetry) -> bool;
    /// Reboots the controller; the connection does not outlive it.
    fn restart(&self) -> OutboundFrame;
    /// A line typed in the console, as the machine takes a command line.
    fn console_line(&self, line: &str) -> OutboundFrame;
    fn features(&self, identity: &Identity, telemetry: Option<&Telemetry>) -> HardwareFeatures;
    /// Wire plan for a command, using the fresh telemetry it was admitted with.
    fn plan(&self, command: &MachineCommand, telemetry: &Telemetry) -> CommandPlan;
    /// The contact a probe touch's line reports (`MachineCommand::ProbeTouch`), machine
    /// coordinates in mm; None for other text, and for a firmware that reports none.
    fn probe_contact(&self, _text: &str) -> Option<ProbeContact> {
        None
    }
    fn rules(&self) -> &dyn FirmwareRules;
    /// The ranges its manual controls accept; commands outside them are refused.
    fn limits(&self) -> &ControlLimits;
    /// How its manual controls are laid out.
    fn control_layout(&self) -> ControlLayout;
    fn prepare_program(&self, source: &str) -> Result<PreparedProgram, ProgramError>;
    /// A prepared program as it plays from a line past its first, or why it cannot start there.
    fn start_program(&self, program: &PreparedProgram, line: u64) -> Result<PreparedProgram, ProgramError>;
    fn job(&self) -> &dyn JobProtocol;
    fn configuration(&self) -> Option<&dyn ConfigurationProtocol>;
    /// None when it stores no anchors.
    fn anchors(&self) -> Option<&dyn AnchorsProtocol>;
    /// None when it does not report what its tool setter measured.
    fn tool_setter(&self) -> Option<&dyn ToolSetterProtocol>;
    fn height_map(&self) -> &dyn HeightMapProtocol;
    /// None when it does not report its switches.
    fn switches(&self) -> Option<&dyn SwitchesProtocol>;
    /// None when it has no clock.
    fn clock(&self) -> Option<&dyn ClockProtocol>;
    /// What proves the machine ready for a command sent without the user (after a boot); None
    /// when a fresh admitted status is enough.
    fn readiness(&self) -> Option<&dyn ReadinessProtocol>;
    fn camera_url(&self, device: &ConnectedDevice) -> Option<String>;
}
