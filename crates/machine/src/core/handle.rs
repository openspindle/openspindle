//! The controller's handle, for any thread: the controller runs on its own thread with a
//! current-thread runtime, as the TS controller runs in its own process, and the handle sends it
//! requests. Each request is sent when its method is called and runs at once on that thread, so
//! none waits behind another; Stop has its own channel, read before any other request.

use std::future::Future;
use std::rc::Rc;
use std::sync::Arc;

use openspindle_machine_contract::anchors::{AnchorConfiguration, WriteAnchorsRequest, WriteAnchorsResult};
use openspindle_machine_contract::commands::{MachineCommand, ProbeContact};
use openspindle_machine_contract::configuration::{
    FirmwareConfiguration, WriteConfigurationRequest, WriteConfigurationResult,
};
use openspindle_machine_contract::console::ConsoleEntry;
use openspindle_machine_contract::height_map::HeightMap;
use openspindle_machine_contract::job::{PrepareResult, RunRequest};
use openspindle_machine_contract::simulator::SimulatedBed;
use openspindle_machine_contract::snapshot::{
    ConnectRequest, DisconnectRequest, MachineSnapshot, NetworkDevice,
};
use openspindle_machine_contract::switches::SwitchReport;
use tokio::sync::{broadcast, mpsc, oneshot, watch};

use crate::firmware::adapter::FirmwareAdapter;

use super::controller::MachineController;
use super::errors::{MachineError, MachineErrorCode, MachineResult};
use super::ports::{Clock, system_clock};
use super::trace::{ProtocolTrace, TraceEntry};

type Job = Box<dyn FnOnce(&Rc<MachineController>) + Send>;

pub struct MachineOptions {
    pub adapter: &'static dyn FirmwareAdapter,
    pub clock: Clock,
    /// Why there is no connection as the controller starts, which its snapshots report until
    /// the next connect.
    pub error: Option<String>,
}

impl MachineOptions {
    pub fn new(adapter: &'static dyn FirmwareAdapter) -> Self {
        Self { adapter, clock: system_clock(), error: None }
    }
}

fn stopped() -> MachineError {
    MachineError::new(MachineErrorCode::ConnectionLost, "The machine controller stopped.")
}

/// Sends requests to the controller's thread; cloned freely. The thread ends, and with it the
/// connection, once every handle is dropped.
#[derive(Clone)]
pub struct MachineHandle {
    requests: mpsc::UnboundedSender<Job>,
    stops: mpsc::UnboundedSender<Job>,
    snapshots: watch::Receiver<Arc<MachineSnapshot>>,
    trace: ProtocolTrace,
}

impl MachineHandle {
    /// Starts the controller on its own thread.
    pub fn start(options: MachineOptions) -> std::io::Result<Self> {
        let (requests, mut requested) = mpsc::unbounded_channel::<Job>();
        let (stops, mut stopping) = mpsc::unbounded_channel::<Job>();
        let (snapshot, snapshots) = watch::channel(Arc::new(MachineSnapshot::disconnected(0, None, None)));
        let trace = ProtocolTrace::new(options.clock.clone());
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
        let controller_trace = trace.clone();
        std::thread::Builder::new().name("machine".into()).spawn(move || {
            let local = tokio::task::LocalSet::new();
            local.block_on(&runtime, async move {
                let controller = MachineController::new(
                    options.adapter,
                    options.clock,
                    controller_trace,
                    snapshot,
                    options.error,
                );
                controller.snapshot();
                loop {
                    let job = tokio::select! {
                        biased;
                        Some(job) = stopping.recv() => job,
                        Some(job) = requested.recv() => job,
                        else => break,
                    };
                    job(&controller);
                }
                controller.dispose();
            });
        })?;
        Ok(Self { requests, stops, snapshots, trace })
    }

    /// Runs `work` on the controller's thread, sent now; its result arrives through the future.
    fn call<T, F, Fut>(
        &self,
        channel: &mpsc::UnboundedSender<Job>,
        work: F,
    ) -> impl Future<Output = MachineResult<T>> + Send + use<T, F, Fut>
    where
        T: Send + 'static,
        F: FnOnce(Rc<MachineController>) -> Fut + Send + 'static,
        Fut: Future<Output = MachineResult<T>> + 'static,
    {
        let (settle, settled) = oneshot::channel();
        let sent = channel.send(Box::new(move |controller: &Rc<MachineController>| {
            let controller = controller.clone();
            tokio::task::spawn_local(async move {
                let _ = settle.send(work(controller).await);
            });
        }));
        async move {
            sent.map_err(|_| stopped())?;
            settled.await.unwrap_or_else(|_| Err(stopped()))
        }
    }

    fn request<T, F, Fut>(&self, work: F) -> impl Future<Output = MachineResult<T>> + Send + use<T, F, Fut>
    where
        T: Send + 'static,
        F: FnOnce(Rc<MachineController>) -> Fut + Send + 'static,
        Fut: Future<Output = MachineResult<T>> + 'static,
    {
        self.call(&self.requests, work)
    }

    /// Every snapshot, latest wins.
    pub fn snapshots(&self) -> watch::Receiver<Arc<MachineSnapshot>> {
        self.snapshots.clone()
    }

    pub fn snapshot(&self) -> Arc<MachineSnapshot> {
        self.snapshots.borrow().clone()
    }

    /// The machine console so far, oldest first; `console` follows it from now.
    pub fn console_backlog(&self) -> Vec<ConsoleEntry> {
        self.trace.console_backlog()
    }

    /// New console entries; a slow reader skips entries, it never holds up the controller.
    pub fn console(&self) -> broadcast::Receiver<ConsoleEntry> {
        self.trace.watch_console()
    }

    /// The recent exchange with the machine, for Help › Export Protocol Trace.
    pub fn protocol_trace(&self) -> Vec<TraceEntry> {
        self.trace.entries()
    }

    pub fn discover(&self) -> impl Future<Output = MachineResult<Vec<NetworkDevice>>> + Send + use<> {
        self.request(move |controller| async move { controller.discover().await })
    }

    pub fn connect(
        &self,
        request: ConnectRequest,
    ) -> impl Future<Output = MachineResult<Arc<MachineSnapshot>>> + Send + use<> {
        self.request(move |controller| async move { controller.connect(request).await })
    }

    pub fn disconnect(
        &self,
        request: DisconnectRequest,
    ) -> impl Future<Output = MachineResult<Arc<MachineSnapshot>>> + Send + use<> {
        self.request(move |controller| async move { controller.disconnect(request) })
    }

    pub fn reset(&self) -> impl Future<Output = MachineResult<Arc<MachineSnapshot>>> + Send + use<> {
        self.request(move |controller| async move { controller.reset().await })
    }

    pub fn command(
        &self,
        command: MachineCommand,
    ) -> impl Future<Output = MachineResult<Arc<MachineSnapshot>>> + Send + use<> {
        self.request(move |controller| async move { controller.execute(command, None).await })
    }

    /// One probe touch, and the contact the machine reported for it.
    pub fn probe_touch(
        &self,
        command: MachineCommand,
    ) -> impl Future<Output = MachineResult<ProbeContact>> + Send + use<> {
        self.request(move |controller| async move { controller.probe_touch(command).await })
    }

    /// A line typed in the console.
    pub fn console_line(
        &self,
        line: String,
    ) -> impl Future<Output = MachineResult<Arc<MachineSnapshot>>> + Send + use<> {
        self.request(move |controller| async move { controller.send_console_line(&line).await })
    }

    /// The setup's bed, for the simulator only.
    pub fn simulate_bed(
        &self,
        bed: SimulatedBed,
    ) -> impl Future<Output = MachineResult<Arc<MachineSnapshot>>> + Send + use<> {
        self.request(move |controller| async move { controller.simulate_bed(bed).await })
    }

    /// Stops whatever runs; read before every other request.
    pub fn stop(&self) -> impl Future<Output = MachineResult<Arc<MachineSnapshot>>> + Send + use<> {
        self.call(&self.stops, move |controller| async move { controller.stop().await })
    }

    /// The normalized program the firmware would execute, or why it cannot.
    pub fn prepare(
        &self,
        source: Arc<str>,
        start_line: Option<u64>,
    ) -> impl Future<Output = MachineResult<Arc<PrepareResult>>> + Send + use<> {
        self.request(move |controller| async move { controller.prepare(source, start_line).await })
    }

    pub fn run(
        &self,
        request: RunRequest,
    ) -> impl Future<Output = MachineResult<Arc<MachineSnapshot>>> + Send + use<> {
        self.request(move |controller| async move { controller.run(request).await })
    }

    /// Clears a finished job from the snapshot.
    pub fn dismiss_job(&self) -> impl Future<Output = MachineResult<Arc<MachineSnapshot>>> + Send + use<> {
        self.request(move |controller| async move { Ok(controller.dismiss_job()) })
    }

    pub fn read_anchors(&self) -> impl Future<Output = MachineResult<AnchorConfiguration>> + Send + use<> {
        self.request(move |controller| controller.read_anchors(None))
    }

    pub fn write_anchors(
        &self,
        request: WriteAnchorsRequest,
    ) -> impl Future<Output = MachineResult<WriteAnchorsResult>> + Send + use<> {
        self.request(move |controller| async move { controller.write_anchors(request).await })
    }

    pub fn read_height_map(&self) -> impl Future<Output = MachineResult<HeightMap>> + Send + use<> {
        self.request(move |controller| controller.read_height_map(None))
    }

    pub fn read_switches(&self) -> impl Future<Output = MachineResult<SwitchReport>> + Send + use<> {
        self.request(move |controller| async move { controller.read_switches().await })
    }

    pub fn read_configuration(
        &self,
    ) -> impl Future<Output = MachineResult<FirmwareConfiguration>> + Send + use<> {
        self.request(move |controller| async move { controller.read_configuration(None).await })
    }

    pub fn write_configuration(
        &self,
        request: WriteConfigurationRequest,
    ) -> impl Future<Output = MachineResult<WriteConfigurationResult>> + Send + use<> {
        self.request(move |controller| async move { controller.write_configuration(request).await })
    }
}
