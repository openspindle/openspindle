//! What the controller publishes: one snapshot of the connection, the machine and its job, and the requests that connect and disconnect it.

use std::collections::BTreeMap;

use openspindle_reasons::Reason;
use serde::{Deserialize, Serialize};

use crate::Invalid;
use crate::anchors::AnchorConfiguration;
use crate::commands::{CommandKind, ControlLimits};
use crate::job::JobState;
use crate::primitives::{validate_display_name, validate_local_ipv4, validate_port};
use crate::telemetry::Telemetry;

/// The machine's model, as its firmware adapter names it; fixture machine definitions are made for models.
pub type MachineModel = String;

/// Where a machine is, as Connect names it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConnectTarget {
    pub host: String,
    pub port: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

impl ConnectTarget {
    pub fn validate(&self) -> Result<(), Invalid> {
        validate_local_ipv4(&self.host)?;
        validate_port(f64::from(self.port))?;
        self.name.as_deref().map_or(Ok(()), validate_display_name)
    }
}

/// Connect, and whether the user confirmed leaving a running job: disconnecting never stops
/// the program and the app's Stop goes with the connection, so while a job is active the
/// controller refuses to connect to another device without it (`confirmation-required`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConnectRequest {
    pub host: String,
    pub port: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirmed: Option<bool>,
}

impl ConnectRequest {
    pub fn target(&self) -> ConnectTarget {
        ConnectTarget { host: self.host.clone(), port: self.port, name: self.name.clone() }
    }

    pub fn validate(&self) -> Result<(), Invalid> {
        self.target().validate()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DisconnectRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirmed: Option<bool>,
}

/// A machine discovery found on the network.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetworkDevice {
    pub name: String,
    pub host: String,
    pub port: u16,
    pub busy: bool,
}

impl NetworkDevice {
    /// Whether it is the simulator: a device on this computer.
    pub fn is_simulator(&self) -> bool {
        crate::simulator::is_simulator(&self.host)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectedDevice {
    pub name: String,
    pub host: String,
    pub port: u16,
    pub model: MachineModel,
}

impl ConnectedDevice {
    /// Whether it is the simulator: a device on this computer.
    pub fn is_simulator(&self) -> bool {
        crate::simulator::is_simulator(&self.host)
    }

    /// Stable identity used for device profiles and height maps.
    pub fn machine_id(&self) -> String {
        format!("{}:{}", self.model, self.name)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MachineFeatures {
    /// Automatic tool changer; manual machines wait in Tool state instead.
    pub atc: bool,
    pub camera: bool,
    pub bed_clean: bool,
    /// Stored anchors, which stock, fixtures and the work origin can be kept relative to.
    pub anchors: bool,
    pub configuration: bool,
}

/// What availability is keyed by: every command, and the machine's other requests.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AvailabilityKey {
    Jog,
    Home,
    Unlock,
    Zero,
    TouchOff,
    SetWorkOffset,
    GoTo,
    MoveTo,
    SpindleStart,
    SpindleStop,
    Light,
    LightOffWhenIdle,
    Beep,
    Vacuum,
    VacuumAuto,
    FeedOverride,
    SpindleOverride,
    Pause,
    Resume,
    ConfirmToolChange,
    ClearHeightMap,
    SetTool,
    ChangeTool,
    ProbeTouch,
    Run,
    ReadAnchors,
    WriteAnchors,
    ReadConfiguration,
    WriteConfiguration,
    ReadHeightMap,
    /// The machine's switches, as diagnosis inspects them.
    ReadSwitches,
    Stop,
    Reset,
    /// A line typed in the console.
    Console,
}

impl AvailabilityKey {
    pub const ALL: [Self; 34] = [
        Self::Jog,
        Self::Home,
        Self::Unlock,
        Self::Zero,
        Self::TouchOff,
        Self::SetWorkOffset,
        Self::GoTo,
        Self::MoveTo,
        Self::SpindleStart,
        Self::SpindleStop,
        Self::Light,
        Self::LightOffWhenIdle,
        Self::Beep,
        Self::Vacuum,
        Self::VacuumAuto,
        Self::FeedOverride,
        Self::SpindleOverride,
        Self::Pause,
        Self::Resume,
        Self::ConfirmToolChange,
        Self::ClearHeightMap,
        Self::SetTool,
        Self::ChangeTool,
        Self::ProbeTouch,
        Self::Run,
        Self::ReadAnchors,
        Self::WriteAnchors,
        Self::ReadConfiguration,
        Self::WriteConfiguration,
        Self::ReadHeightMap,
        Self::ReadSwitches,
        Self::Stop,
        Self::Reset,
        Self::Console,
    ];

    /// The command a key is for; None for the machine's other requests.
    pub fn command(self) -> Option<CommandKind> {
        CommandKind::ALL.get(self as usize).copied()
    }
}

impl From<CommandKind> for AvailabilityKey {
    fn from(kind: CommandKind) -> Self {
        Self::ALL[kind as usize]
    }
}

/// The single source of every enabled/disabled decision and its reason.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Availability {
    pub allowed: bool,
    /// Allowed, but it waits until the running job ends.
    pub deferred: bool,
    /// Refused because what it asks for is under way now: its control shows that it is.
    pub pending: bool,
    pub reason: Option<Reason>,
}

impl Availability {
    pub fn allowed() -> Self {
        Self { allowed: true, deferred: false, pending: false, reason: None }
    }

    pub fn unavailable(reason: impl Into<Reason>) -> Self {
        Self { allowed: false, deferred: false, pending: false, reason: Some(reason.into()) }
    }

    /// Refused while what it asks for is under way, `doing` saying what that is ("Reading NC
    /// programs…").
    pub fn pending(doing: impl Into<Reason>) -> Self {
        Self { allowed: false, deferred: false, pending: true, reason: Some(doing.into()) }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ActivityKind {
    Connect,
    Command,
    Stop,
    Anchors,
    HeightMap,
    Configuration,
    Inspection,
    Run,
}

/// The operation in progress.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Activity {
    pub kind: ActivityKind,
    pub label: String,
    pub started_at: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DeferredKind {
    ReadAnchors,
    ReadHeightMap,
}

/// A read asked for while a program runs, which goes once it ends.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeferredOperation {
    pub id: String,
    pub kind: DeferredKind,
    pub requested_at: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ConnectionStatus {
    Disconnected,
    Connecting,
    Connected,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Connection {
    /// Changes on every connection, even to the same network address.
    pub id: Option<String>,
    pub status: ConnectionStatus,
    pub device: Option<ConnectedDevice>,
    pub error: Option<String>,
    /// Reset rebooted the machine; the same device is connected again once it answers.
    pub restarting: bool,
    /// The connection dropped under a job, and the controller is connecting to its machine again.
    pub reconnecting: bool,
    /// Settings were saved on the machine over this connection that it applies only once it
    /// restarts. A new connection, as after Reset, starts without them.
    pub restart_needed: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AnchorsState {
    pub value: Option<AnchorConfiguration>,
    pub reading: bool,
    pub error: Option<String>,
}

/// What the machine's tool setter measured, as its firmware keeps it: the machine Z at which a
/// tool met the setter, in millimetres. Machine coordinates place the spindle, not the tool's
/// tip, so where a tip is follows from it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolSetterReading {
    /// The tool in the spindle, as the firmware numbers it.
    pub tool: i64,
    /// The machine Z at which the reference tool met the setter: the tool work Z was last set
    /// with.
    pub reference_z: f64,
    /// The machine Z at which the tool in the spindle met the setter.
    pub current_z: f64,
    /// `current_z` − `reference_z`, as the firmware offsets the tool by.
    pub offset: f64,
    /// When it was read (ms since the epoch, by the controller's clock).
    pub read_at: f64,
}

/// How the machine's manual controls are laid out, as its firmware adapter says: the jog pad
/// follows the machine, not a fixed convention.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ControlLayout {
    /// Y+ sits at the bottom of the jog pad: the machine moves its bed, and Y+ brings it towards
    /// whoever stands in front of the machine.
    pub y_positive_down: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lockout {
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MachineSnapshot {
    pub revision: u64,
    pub connection: Connection,
    pub features: Option<MachineFeatures>,
    pub telemetry: Option<Telemetry>,
    pub availability: BTreeMap<AvailabilityKey, Availability>,
    pub activity: Option<Activity>,
    pub deferred: Vec<DeferredOperation>,
    pub job: Option<JobState>,
    pub anchors: AnchorsState,
    /// Set when an outcome is unknown; only Stop is admitted until it clears.
    pub lockout: Option<Lockout>,
    /// The connected machine's control limits; None without one.
    pub limits: Option<ControlLimits>,
    /// The connected machine's control layout; None without one, which is left out of the JSON.
    #[serde(default, rename = "controlLayout", skip_serializing_if = "Option::is_none")]
    pub control_layout: Option<ControlLayout>,
    /// What the connected machine's tool setter measured for the tool in its spindle, as last
    /// read; None until it is read, or for a machine that does not report it, which is left out of the JSON.
    #[serde(default, rename = "toolSetter", skip_serializing_if = "Option::is_none")]
    pub tool_setter: Option<ToolSetterReading>,
}

/// Every request refused, for the same reason.
pub fn unavailable(reason: &str) -> BTreeMap<AvailabilityKey, Availability> {
    AvailabilityKey::ALL.into_iter().map(|key| (key, Availability::unavailable(reason))).collect()
}

impl MachineSnapshot {
    /// No connection: everything refused, with `reason`, and why the last one ended.
    pub fn disconnected(revision: u64, reason: Option<&str>, error: Option<String>) -> Self {
        Self {
            revision,
            connection: Connection {
                id: None,
                status: ConnectionStatus::Disconnected,
                device: None,
                error,
                restarting: false,
                reconnecting: false,
                restart_needed: false,
            },
            features: None,
            telemetry: None,
            availability: unavailable(reason.unwrap_or("Connect a machine first.")),
            activity: None,
            deferred: vec![],
            job: None,
            anchors: AnchorsState { value: None, reading: false, error: None },
            lockout: None,
            limits: None,
            control_layout: None,
            tool_setter: None,
        }
    }

    /// The availability of `key`; refused when the controller did not decide it.
    pub fn availability_of(&self, key: AvailabilityKey) -> Availability {
        self.availability.get(&key).cloned().unwrap_or_else(|| Availability::unavailable("Not available."))
    }

    pub fn is_connected(&self) -> bool {
        self.connection.status == ConnectionStatus::Connected
    }

    pub fn job_active(&self) -> bool {
        self.job.as_ref().is_some_and(JobState::is_active)
    }
}
