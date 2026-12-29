//! The machine port. Its DTOs are the machine contract's (`openspindle-machine-contract`),
//! re-exported here by the contract's names; the port adds only what the contract does not
//! hold: the camera picture, the protocol trace, the errors a request fails with, and the
//! `MachinePort` trait.
//!
//! The contract's readings keep its wire types: timestamps are `f64` milliseconds since the
//! Unix epoch, whole numbers a firmware reports (tools, lines, alarms) are as it writes them.
//! Readings a machine does not report stay `None` and are never estimated.

use std::sync::Arc;

use tokio::sync::{broadcast, watch};

use crate::BoxFuture;

pub mod camera;
pub mod trace;

pub use camera::CameraFrame;
pub use openspindle_domain::probing::tasks::grid::analysis::{
    FlatnessReason, FlatnessVerdict, GridPosition, GridSize, HeightMapAnalysis, HeightOutlier,
    HeightStatistics, SampleCounts, SurfaceFit,
};
pub use openspindle_machine_contract::anchors::{
    AnchorConfiguration, AnchorPosition, AnchorSource, MachineAnchor, WriteAnchorsRequest, WriteAnchorsResult,
};
pub use openspindle_machine_contract::assists::{AssistKey, AssistMode, SetupAssists};
pub use openspindle_machine_contract::commands::{
    ControlLimits, GoToTarget, MachineCommand, MachineTravel, MoveApproach, ProbeContact, TRAVEL_MARGIN,
};
pub use openspindle_machine_contract::configuration::{
    ConfigurationChange, FirmwareConfiguration, PictureSize, VACUUM_DEFAULT_POWER_RANGE,
    WriteConfigurationRequest, WriteConfigurationResult,
};
pub use openspindle_machine_contract::console::{ConsoleDirection, ConsoleEntry, ConsoleTone};
pub use openspindle_machine_contract::height_map::HeightMap;
pub use openspindle_machine_contract::job::{
    ChangeReason, GridStatus, JobFault, JobMeasurement, JobPhase, JobState, JobTransfer, JobWait,
    PrepareResult, PreparedProgram, ProgramChange, ProgramInfo, ProgramPart, ProgramStart, RunRequest,
    TouchTarget, WaitReason,
};
pub use openspindle_machine_contract::simulator::{SimulatedBed, SimulatedStock};
pub use openspindle_machine_contract::snapshot::{
    Activity, ActivityKind, AnchorsState, Availability, AvailabilityKey, ConnectRequest, ConnectTarget,
    ConnectedDevice, Connection, ConnectionStatus, ControlLayout, DeferredKind, DeferredOperation,
    DisconnectRequest, Lockout, MachineFeatures, MachineSnapshot, NetworkDevice, ToolSetterReading,
};
pub use openspindle_machine_contract::switches::{HomeSwitch, SwitchAxis, SwitchEnd, SwitchReport};
pub use openspindle_machine_contract::telemetry::{
    Axis, JobProgress, MachineState, Position, TELEMETRY_FRESH_MS, Telemetry, Units,
};
pub use trace::{TraceDirection, TraceEntry};

// ---------------------------------------------------------------------------------------------
// Port

/// Why a machine request failed. Nothing retries automatically: no variant implies a retry.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum MachineError {
    /// Admission refused the request before anything was sent.
    #[error("{0}")]
    Refused(String),
    /// The request leaves a running job without the app's Stop; it goes through once it says
    /// the user confirmed it.
    #[error("confirmation required")]
    ConfirmationRequired,
    /// No verified connection.
    #[error("not connected")]
    NotConnected,
    /// The controller cannot take the request now (another operation holds the machine).
    #[error("the machine is busy")]
    Busy,
    /// The machine answered with an error.
    #[error("{0}")]
    Rejected(String),
    /// An acknowledgement or telemetry check did not come in time.
    #[error("the machine did not answer in time")]
    Timeout,
    /// The request was sent but its effect was not observed: the outcome is unknown and it may
    /// have run. Read the snapshot; never treat this as a failure.
    #[error("{0}")]
    Unverified(String),
    /// The request was cancelled before it finished (a newer request or a disconnect took over).
    #[error("the request was cancelled")]
    Cancelled,
    /// The connection failed or was lost.
    #[error("connection: {0}")]
    Transport(String),
}

/// The machine controller. Snapshots are latest-wins; console entries are a bounded broadcast
/// (a slow reader skips entries, it never blocks the controller). Nothing moves the machine but
/// these calls.
///
/// An adapter may act when a method is called or when its future is first polled. Callers spawn
/// every future they get and never drop one expecting it to cancel the request. Stop acts when it
/// is called.
pub trait MachinePort: Send + Sync {
    fn snapshots(&self) -> watch::Receiver<Arc<MachineSnapshot>>;
    fn console(&self) -> broadcast::Receiver<ConsoleEntry>;
    fn discover(&self) -> BoxFuture<'_, Result<Vec<NetworkDevice>, MachineError>>;
    fn connect(&self, req: ConnectRequest) -> BoxFuture<'_, Result<(), MachineError>>;
    fn disconnect(&self, req: DisconnectRequest) -> BoxFuture<'_, Result<(), MachineError>>;
    fn command(&self, cmd: MachineCommand) -> BoxFuture<'_, Result<(), MachineError>>;
    /// One probe touch (`MachineCommand::ProbeTouch`, admitted as that command is) and where it
    /// touched, as the machine reported it. Verified like any command, never retried; Stop
    /// stops it. A machine that cannot report a touch refuses it.
    fn probe_touch(&self, cmd: MachineCommand) -> BoxFuture<'_, Result<ProbeContact, MachineError>>;
    fn run(&self, job: RunRequest) -> BoxFuture<'_, Result<(), MachineError>>;
    /// A line typed in the console, for the machine as typed; admitted like a command
    /// (`AvailabilityKey::Console`) and held to the machine's program rules.
    fn console_line(&self, line: String) -> BoxFuture<'_, Result<(), MachineError>>;
    /// Tells a simulated device what is on its bed, so it probes against it. Moves nothing.
    /// A real machine refuses it (`MachineError::Refused`).
    fn simulate_bed(&self, bed: SimulatedBed) -> BoxFuture<'_, Result<(), MachineError>>;
    /// Restarts the controller (`AvailabilityKey::Reset`); the same device is connected again
    /// once it answers (`Connection::restarting`).
    fn reset(&self) -> BoxFuture<'_, Result<(), MachineError>>;
    /// Stops whatever runs. Never queued behind other requests.
    fn stop(&self) -> BoxFuture<'_, Result<(), MachineError>>;

    /// The program as the connected machine's firmware would execute it, from `start_line` when
    /// given, or why it cannot. Sends nothing and moves nothing.
    fn prepare(
        &self,
        source: Arc<str>,
        start_line: Option<u64>,
    ) -> BoxFuture<'_, Result<Arc<PrepareResult>, MachineError>>;
    /// Clears a finished job from the snapshot. Moves nothing.
    fn dismiss_job(&self) -> BoxFuture<'_, Result<(), MachineError>>;
    /// The anchors the machine stores (`AvailabilityKey::ReadAnchors`); while a job runs the
    /// read waits until it ends (`MachineSnapshot::deferred`).
    fn read_anchors(&self) -> BoxFuture<'_, Result<AnchorConfiguration, MachineError>>;
    /// Stores anchors on the machine (`AvailabilityKey::WriteAnchors`): it changes its settings.
    fn write_anchors(
        &self,
        req: WriteAnchorsRequest,
    ) -> BoxFuture<'_, Result<WriteAnchorsResult, MachineError>>;
    /// The height map the machine probed last (`AvailabilityKey::ReadHeightMap`).
    fn read_height_map(&self) -> BoxFuture<'_, Result<HeightMap, MachineError>>;
    /// The machine's home switches and probe input (`AvailabilityKey::ReadSwitches`).
    fn read_switches(&self) -> BoxFuture<'_, Result<SwitchReport, MachineError>>;
    /// The machine's saved configuration (`AvailabilityKey::ReadConfiguration`).
    fn read_configuration(&self) -> BoxFuture<'_, Result<FirmwareConfiguration, MachineError>>;
    /// Saves a change to the configuration it was read from (`AvailabilityKey::WriteConfiguration`).
    fn write_configuration(
        &self,
        req: WriteConfigurationRequest,
    ) -> BoxFuture<'_, Result<WriteConfigurationResult, MachineError>>;
    /// The recent exchange with the machine, oldest first, for Help › Export Protocol Trace.
    fn protocol_trace(&self) -> Vec<TraceEntry>;
    /// The console so far, oldest first; `console` follows it from now.
    fn console_backlog(&self) -> Vec<ConsoleEntry>;
    /// The port a device listens on unless told otherwise, as the firmware adapter says: what
    /// the Connect dialog starts with.
    fn default_port(&self) -> u16;
    /// The connected device's camera stream, as its firmware adapter names it, for the camera
    /// port; None without a connection or a camera.
    fn camera_url(&self) -> Option<String>;
}
