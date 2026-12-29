//! The camera: the Device card's and the Job picture-in-picture's stream, the card's fullscreen
//! and the picture-in-picture's size.
//!
//! Start asks for the stream; it is open while it is asked for and can be seen: a machine with a
//! camera is connected, and the picture-in-picture is not minimized. Minimizing closes it and
//! showing it again reopens it. A new device, or another page, starts stopped. The simulator has
//! no camera to stream: its picture is drawn from the scene, so nothing opens for it.

// The core's own types and imports (`Core`, `Event`, the ports and the state).
use super::*;

use openspindle_ports::{CameraError, CameraFrame};

use crate::command::Page;

/// The stream's side of the core: the port's pictures, and the result of each open.
pub(super) struct CameraFeed {
    frames: watch::Receiver<Option<Arc<CameraFrame>>>,
    /// Wakes the UI for each new picture.
    forwarder: JoinHandle<()>,
    opened_tx: std::sync::mpsc::Sender<(u64, Result<(), CameraError>)>,
    opened: Receiver<(u64, Result<(), CameraError>)>,
    /// The open in force, by its number, while the port is opening or open.
    open: Option<u64>,
    attempts: u64,
    /// The device and page the stream was asked for on.
    device: Option<(String, u16)>,
    page: Page,
}

impl CameraFeed {
    pub(super) fn new(services: &Services, runtime: &Handle, waker: &Waker) -> Self {
        let frames = services.camera.frames();
        let mut watched = services.camera.frames();
        let waker = waker.clone();
        let forwarder = runtime.spawn(async move {
            while watched.changed().await.is_ok() {
                waker();
            }
        });
        // Unbounded: one result an open, so it never drops one.
        let (opened_tx, opened) = std::sync::mpsc::channel();
        Self {
            frames,
            forwarder,
            opened_tx,
            opened,
            open: None,
            attempts: 0,
            device: None,
            page: Page::default(),
        }
    }
}

impl Drop for CameraFeed {
    fn drop(&mut self) {
        self.forwarder.abort();
    }
}

impl Core {
    pub(super) fn camera(&mut self, cmd: DeviceCmd) {
        match cmd {
            DeviceCmd::CameraStart => {
                self.state.camera.streaming = true;
                self.state.camera.error = None;
            }
            DeviceCmd::CameraStop => self.state.camera.streaming = false,
            DeviceCmd::CameraFullscreen(on) => self.state.camera.fullscreen = on,
            DeviceCmd::JobCamera(prefs) => {
                self.state.prefs.prefs.job_camera = prefs;
                if self.state.prefs_loaded {
                    self.schedule_prefs_save();
                }
            }
            _ => {}
        }
        let (camera, mut cx) = cx!(self, camera);
        camera.sync(&mut cx);
    }
}

impl Area for CameraFeed {
    /// Takes in the stream's new picture and the opens that ended, and opens or closes the
    /// stream as what shows asks.
    fn follow(&mut self, cx: &mut Cx) -> bool {
        let mut changed = false;
        let device = cx.state.machine.snapshot.connection.device.as_ref().map(|d| (d.host.clone(), d.port));
        let page = cx.state.shell.page;
        if device != self.device || page != self.page {
            self.device = device;
            self.page = page;
            let camera = &mut cx.state.camera;
            changed |= camera.streaming || camera.fullscreen || camera.error.is_some();
            camera.streaming = false;
            camera.fullscreen = false;
            camera.error = None;
        }
        while let Ok((attempt, result)) = self.opened.try_recv() {
            if self.open != Some(attempt) {
                continue;
            }
            cx.state.camera.starting = false;
            if let Err(error) = result {
                self.open = None;
                cx.state.camera.streaming = false;
                cx.state.camera.error = Some(error.to_string());
            }
            changed = true;
        }
        if self.frames.has_changed().unwrap_or(false) {
            let frame = self.frames.borrow_and_update().clone();
            cx.state.camera.frame = frame.filter(|f| f.is_consistent());
            changed = true;
        }
        changed | self.sync(cx)
    }
}

impl CameraFeed {
    /// Opens or closes the stream as what shows asks. True when the state changed.
    fn sync(&mut self, cx: &mut Cx) -> bool {
        let snapshot = &cx.state.machine.snapshot;
        let device = snapshot.connection.device.as_ref();
        let camera = snapshot.features.as_ref().is_some_and(|f| f.camera);
        let hidden = cx.state.shell.page == Page::Job && cx.state.prefs.prefs.job_camera.minimized;
        let simulator = device.is_some_and(|d| d.is_simulator());
        let watching = cx.state.camera.streaming && device.is_some() && camera && !simulator && !hidden;
        match (watching, self.open) {
            (true, None) => {
                self.attempts += 1;
                let attempt = self.attempts;
                self.open = Some(attempt);
                cx.state.camera.starting = true;
                let port = cx.services.camera.clone();
                let url = cx.services.machine.camera_url();
                let tx = self.opened_tx.clone();
                let waker = cx.waker.clone();
                cx.spawn(async move {
                    let result = match url {
                        Some(url) => port.start(url).await,
                        None => Err(CameraError::NotAvailable("Camera unavailable".to_owned())),
                    };
                    // The core is gone once its receiver is.
                    let _ = tx.send((attempt, result));
                    waker();
                });
                true
            }
            (false, Some(_)) => {
                self.open = None;
                cx.services.camera.stop();
                cx.state.camera.starting = false;
                cx.state.camera.frame = None;
                true
            }
            _ => false,
        }
    }
}
