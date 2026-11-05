//! The machine controller (`openspindle-machine`) as the app's `MachinePort`. The port's DTOs
//! are the contract's, so nothing is converted here but the controller's errors and its trace.

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use openspindle_machine::core::handle::{MachineHandle, MachineOptions};
use openspindle_machine::firmware::adapter::FirmwareAdapter;
use openspindle_machine_contract::errors::MachineErrorCode;
use openspindle_ports::{
    AnchorConfiguration, BoxFuture, ConnectRequest, ConsoleDirection, ConsoleEntry, ConsoleTone,
    DisconnectRequest, FirmwareConfiguration, HeightMap, MachineCommand, MachineError, MachinePort,
    MachineSnapshot, NetworkDevice, PrepareResult, ProbeContact, RunRequest, SimulatedBed, SwitchReport,
    TraceEntry, WriteAnchorsRequest, WriteAnchorsResult, WriteConfigurationRequest, WriteConfigurationResult,
};
use tokio::runtime::Handle;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::{broadcast, watch};

pub mod trace;

/// How many console entries a slow reader may fall behind before it skips some.
const CONSOLE_CAPACITY: usize = 256;

/// Why snapshots stop once the controller's thread has ended.
const CONTROLLER_STOPPED: &str = "The machine controller stopped.";

fn now_ms() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|elapsed| elapsed.as_millis() as f64).unwrap_or(0.0)
}

/// The machine controller behind `MachinePort`. Every method hands its request to the
/// controller when it is called, and Stop goes on the controller's own stop channel at once, so
/// nothing waits for its future to be polled. Dropping the adapter ends the controller's thread
/// and with it the connection.
pub struct MachineAdapter {
    handle: MachineHandle,
    /// The firmware adapter the controller runs with: its default port and camera.
    firmware: &'static dyn FirmwareAdapter,
    snapshots: Arc<watch::Sender<Arc<MachineSnapshot>>>,
    console: broadcast::Sender<ConsoleEntry>,
}

impl MachineAdapter {
    /// Starts the controller on its own thread, and on `runtime` the two tasks that forward its
    /// snapshots and console into the port's channels.
    pub fn start(runtime: &Handle, options: MachineOptions) -> std::io::Result<Self> {
        let firmware = options.adapter;
        let handle = MachineHandle::start(options)?;
        let mut contract_snapshots = handle.snapshots();
        let first = contract_snapshots.borrow_and_update().clone();
        let snapshots = Arc::new(watch::channel(first).0);
        let (console, _) = broadcast::channel(CONSOLE_CAPACITY);

        let forwarded = snapshots.clone();
        runtime.spawn(async move {
            let mut last_revision = forwarded.borrow().revision;
            while contract_snapshots.changed().await.is_ok() {
                let snapshot = contract_snapshots.borrow_and_update().clone();
                last_revision = snapshot.revision;
                forwarded.send_replace(snapshot);
            }
            log::warn!("machine controller stopped; its snapshots end");
            forwarded.send_replace(Arc::new(MachineSnapshot::disconnected(
                last_revision + 1,
                Some(CONTROLLER_STOPPED),
                Some(CONTROLLER_STOPPED.to_owned()),
            )));
        });

        let mut contract_console = handle.console();
        let entries = console.clone();
        runtime.spawn(async move {
            let mut next_sequence = 0;
            loop {
                let entry = match contract_console.recv().await {
                    Ok(entry) => {
                        next_sequence = entry.sequence + 1;
                        entry
                    }
                    Err(RecvError::Lagged(skipped)) => ConsoleEntry {
                        // Where the skipped entries began.
                        sequence: next_sequence,
                        at: now_ms(),
                        direction: ConsoleDirection::Note,
                        text: format!("The console fell behind and dropped {skipped} lines."),
                        tone: ConsoleTone::Quiet,
                    },
                    Err(RecvError::Closed) => break,
                };
                // No reader is no error: entries are for whoever listens.
                let _ = entries.send(entry);
            }
        });

        Ok(Self { handle, firmware, snapshots, console })
    }
}

/// Settles a request already sent: its snapshot result is the port's `()`.
/// The controller's failure as the port names it. Its message is the user's: it is kept
/// wherever the port has room for one. A refused, invalid or permission failure is a refusal:
/// nothing was sent.
pub fn error(error: openspindle_machine::core::errors::MachineError) -> MachineError {
    match error.code {
        MachineErrorCode::NotConnected => MachineError::NotConnected,
        MachineErrorCode::Busy => MachineError::Busy,
        MachineErrorCode::ConfirmationRequired => MachineError::ConfirmationRequired,
        MachineErrorCode::Rejected => MachineError::Rejected(error.message),
        MachineErrorCode::Timeout => MachineError::Timeout,
        MachineErrorCode::Unverified => MachineError::Unverified(error.message),
        MachineErrorCode::Cancelled => MachineError::Cancelled,
        MachineErrorCode::ConnectionLost => MachineError::Transport(error.message),
        MachineErrorCode::Refused | MachineErrorCode::Invalid | MachineErrorCode::Permission => {
            MachineError::Refused(error.message)
        }
    }
}

fn settled<T>(
    request: impl Future<Output = Result<T, openspindle_machine::core::errors::MachineError>> + Send + 'static,
) -> BoxFuture<'static, Result<(), MachineError>> {
    Box::pin(async move { request.await.map(|_| ()).map_err(error) })
}

impl MachinePort for MachineAdapter {
    fn snapshots(&self) -> watch::Receiver<Arc<MachineSnapshot>> {
        self.snapshots.subscribe()
    }

    fn console(&self) -> broadcast::Receiver<ConsoleEntry> {
        self.console.subscribe()
    }

    fn discover(&self) -> BoxFuture<'_, Result<Vec<NetworkDevice>, MachineError>> {
        let request = self.handle.discover();
        Box::pin(async move { request.await.map_err(error) })
    }

    fn connect(&self, req: ConnectRequest) -> BoxFuture<'_, Result<(), MachineError>> {
        settled(self.handle.connect(req))
    }

    fn disconnect(&self, req: DisconnectRequest) -> BoxFuture<'_, Result<(), MachineError>> {
        settled(self.handle.disconnect(req))
    }

    fn command(&self, cmd: MachineCommand) -> BoxFuture<'_, Result<(), MachineError>> {
        let held = self.snapshots.borrow().telemetry.as_ref().and_then(|telemetry| telemetry.tool);
        match cmd {
            // The machine's tool change changes nothing for the tool it holds, so to measure that
            // one again it first sets no tool.
            MachineCommand::ChangeTool { tool } if held == Some(tool) => {
                let first = self.handle.command(MachineCommand::SetTool { tool: -1.0 });
                let handle = self.handle.clone();
                Box::pin(async move {
                    first.await.map_err(error)?;
                    handle.command(cmd).await.map(|_| ()).map_err(error)
                })
            }
            _ => settled(self.handle.command(cmd)),
        }
    }

    fn probe_touch(&self, cmd: MachineCommand) -> BoxFuture<'_, Result<ProbeContact, MachineError>> {
        let request = self.handle.probe_touch(cmd);
        Box::pin(async move { request.await.map_err(error) })
    }

    fn run(&self, job: RunRequest) -> BoxFuture<'_, Result<(), MachineError>> {
        settled(self.handle.run(job))
    }

    fn console_line(&self, line: String) -> BoxFuture<'_, Result<(), MachineError>> {
        settled(self.handle.console_line(line))
    }

    fn simulate_bed(&self, bed: SimulatedBed) -> BoxFuture<'_, Result<(), MachineError>> {
        // The controller refuses it unless the connected device is the simulator.
        settled(self.handle.simulate_bed(bed))
    }

    fn reset(&self) -> BoxFuture<'_, Result<(), MachineError>> {
        settled(self.handle.reset())
    }

    fn stop(&self) -> BoxFuture<'_, Result<(), MachineError>> {
        // On the stop channel now, read before any other request.
        settled(self.handle.stop())
    }

    fn prepare(
        &self,
        source: Arc<str>,
        start_line: Option<u64>,
    ) -> BoxFuture<'_, Result<Arc<PrepareResult>, MachineError>> {
        let request = self.handle.prepare(source, start_line);
        Box::pin(async move { request.await.map_err(error) })
    }

    fn dismiss_job(&self) -> BoxFuture<'_, Result<(), MachineError>> {
        settled(self.handle.dismiss_job())
    }

    fn read_anchors(&self) -> BoxFuture<'_, Result<AnchorConfiguration, MachineError>> {
        let request = self.handle.read_anchors();
        Box::pin(async move { request.await.map_err(error) })
    }

    fn write_anchors(
        &self,
        req: WriteAnchorsRequest,
    ) -> BoxFuture<'_, Result<WriteAnchorsResult, MachineError>> {
        let request = self.handle.write_anchors(req);
        Box::pin(async move { request.await.map_err(error) })
    }

    fn read_height_map(&self) -> BoxFuture<'_, Result<HeightMap, MachineError>> {
        let request = self.handle.read_height_map();
        Box::pin(async move { request.await.map_err(error) })
    }

    fn read_switches(&self) -> BoxFuture<'_, Result<SwitchReport, MachineError>> {
        let request = self.handle.read_switches();
        Box::pin(async move { request.await.map_err(error) })
    }

    fn read_configuration(&self) -> BoxFuture<'_, Result<FirmwareConfiguration, MachineError>> {
        let request = self.handle.read_configuration();
        Box::pin(async move { request.await.map_err(error) })
    }

    fn write_configuration(
        &self,
        req: WriteConfigurationRequest,
    ) -> BoxFuture<'_, Result<WriteConfigurationResult, MachineError>> {
        let request = self.handle.write_configuration(req);
        Box::pin(async move { request.await.map_err(error) })
    }

    fn protocol_trace(&self) -> Vec<TraceEntry> {
        trace::protocol_trace(self)
    }

    fn console_backlog(&self) -> Vec<ConsoleEntry> {
        self.handle.console_backlog()
    }

    fn default_port(&self) -> u16 {
        self.firmware.default_port()
    }

    fn camera_url(&self) -> Option<String> {
        let snapshot = self.handle.snapshot();
        let device = snapshot.connection.device.as_ref()?;
        self.firmware.camera_url(device)
    }
}
