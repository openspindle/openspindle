//! Stand-ins for what a run goes without: file dialogs and pictures without a window (the
//! headless session), and Fusion and the built-in simulator where a run must not take their
//! ports from the app (the headless session, and drive checks not given ports of their own).

use std::path::PathBuf;
use std::sync::Arc;

use openspindle_host::simulator::SIMULATOR_PORT;
use openspindle_ports::host::{
    FileFilter, FusionDocument, FusionModel, FusionProgramFile, FusionSendRequest, FusionStatus, Picture,
    SimulatorPatch, SimulatorSettings, SimulatorStatus,
};
use openspindle_ports::{
    BoxFuture, FileDialogs, Finish, Frame3, FusionPort, HostError, Outline, PictureRenderer, SetupId,
    SimulatorControl, ToolpathData,
};
use tokio::sync::watch;

/// Why what is off refuses.
const OFF: &str = "Not in this run.";

fn off<T>() -> Result<T, HostError> {
    Err(HostError::NotAvailable(OFF.to_owned()))
}

/// Answers every dialog as cancelled, at once: there is no window to ask in.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoDialogs;

impl FileDialogs for NoDialogs {
    fn open_project(&self) -> BoxFuture<'_, Option<PathBuf>> {
        Box::pin(async { None })
    }

    fn save_project(&self, _suggested_name: String) -> BoxFuture<'_, Option<PathBuf>> {
        Box::pin(async { None })
    }

    fn open_files(&self, _title: String, _filter: FileFilter) -> BoxFuture<'_, Vec<PathBuf>> {
        Box::pin(async { Vec::new() })
    }

    fn save_file(
        &self,
        _title: String,
        _suggested_name: String,
        _filter: FileFilter,
    ) -> BoxFuture<'_, Option<PathBuf>> {
        Box::pin(async { None })
    }
}

/// No GPU: no pictures drawn.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoPictureRenderer;

impl PictureRenderer for NoPictureRenderer {
    fn setup(
        &self,
        _outline: Arc<Outline>,
        _plate: SetupId,
        _part: Option<Arc<[u8]>>,
        _toolpath: Option<Arc<ToolpathData>>,
        _stamp: String,
    ) -> Result<Picture, HostError> {
        off()
    }

    fn model(
        &self,
        _parts: Vec<(Arc<[u8]>, Frame3)>,
        _finish: Finish,
        _own_colours: bool,
        _stamp: String,
    ) -> Result<Picture, HostError> {
        off()
    }
}

/// Never paired with Fusion, and listening for no pairing offers.
#[derive(Debug)]
pub struct NoFusion {
    status: watch::Sender<FusionStatus>,
}

impl Default for NoFusion {
    fn default() -> Self {
        Self { status: watch::channel(FusionStatus::default()).0 }
    }
}

impl FusionPort for NoFusion {
    fn status(&self) -> watch::Receiver<FusionStatus> {
        self.status.subscribe()
    }

    fn pair(&self, _request_id: String, _code: String) -> BoxFuture<'_, Result<(), HostError>> {
        Box::pin(async { off() })
    }

    fn dismiss_pairing(&self, _request_id: String) {}

    fn documents(&self) -> BoxFuture<'_, Result<Vec<FusionDocument>, HostError>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn send_document(&self, _id: String) -> BoxFuture<'_, Result<(), HostError>> {
        Box::pin(async { off() })
    }

    fn send_setup(&self, _document: String, _setup: i64) -> BoxFuture<'_, Result<(), HostError>> {
        Box::pin(async { off() })
    }

    fn disconnect(&self) {}

    fn send_info(&self, _id: String) -> BoxFuture<'_, Result<FusionSendRequest, HostError>> {
        Box::pin(async { off() })
    }

    fn send_program(
        &self,
        _id: String,
        _setup: usize,
    ) -> BoxFuture<'_, Result<FusionProgramFile, HostError>> {
        Box::pin(async { off() })
    }

    fn send_part(&self, _id: String, _setup: usize) -> BoxFuture<'_, Result<Option<FusionModel>, HostError>> {
        Box::pin(async { Ok(None) })
    }

    fn link_send(&self, _id: String, _project: PathBuf) -> BoxFuture<'_, Result<(), HostError>> {
        Box::pin(async { off() })
    }

    fn dismiss_send(&self, _id: String) {}
}

/// The built-in simulator, off and never started.
#[derive(Debug)]
pub struct NoSimulator {
    status: watch::Sender<SimulatorStatus>,
}

impl Default for NoSimulator {
    fn default() -> Self {
        Self { status: watch::channel(SimulatorStatus::Stopped).0 }
    }
}

impl SimulatorControl for NoSimulator {
    fn settings(&self) -> SimulatorSettings {
        SimulatorSettings { enabled: false, port: SIMULATOR_PORT, speed: 1 }
    }

    fn status(&self) -> watch::Receiver<SimulatorStatus> {
        self.status.subscribe()
    }

    fn update(&self, _patch: SimulatorPatch) -> BoxFuture<'_, Result<SimulatorSettings, HostError>> {
        Box::pin(async { off() })
    }

    fn start(&self) -> BoxFuture<'_, Result<(), HostError>> {
        Box::pin(async { off() })
    }

    fn stop(&self) -> BoxFuture<'_, Result<(), HostError>> {
        Box::pin(async { Ok(()) })
    }

    fn set_speed(&self, _speed: u8) -> BoxFuture<'_, Result<(), HostError>> {
        Box::pin(async { off() })
    }
}
