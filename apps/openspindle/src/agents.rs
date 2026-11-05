//! The control channel AI agents reach the app on, as the "Allow AI agents" setting (or
//! `--control`, for development) wants it: started and stopped between frames, never holding
//! one. The stale-file check, which may wait on a socket, runs on the runtime.

use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::Duration;

use openspindle_app::{Core, Waker};
use openspindle_control::{AgentsHub, ControlServer};
use tokio::runtime::Handle;

pub struct AgentsChannel {
    hub: Arc<AgentsHub>,
    /// The data folder, where the token file goes.
    folder: PathBuf,
    /// `--control[=PORT]`: on for this run whatever the setting says (0 for any free port).
    developer: Option<u16>,
    runtime: Handle,
    waker: Waker,
    server: Option<ControlServer>,
    /// The stale-file check under way, before a start.
    probe: Option<Receiver<io::Result<()>>>,
    /// The last start failed: no new one until the setting goes off and on again.
    failed: bool,
}

impl AgentsChannel {
    pub fn new(
        hub: Arc<AgentsHub>,
        folder: PathBuf,
        developer: Option<u16>,
        runtime: Handle,
        waker: Waker,
    ) -> Self {
        hub.set_developer_override(developer.is_some());
        Self { hub, folder, developer, runtime, waker, server: None, probe: None, failed: false }
    }

    /// Starts or stops the channel as the setting or the developer override wants it, and answers
    /// its calls. Never blocks. Returns when it wants to look again, for `request_repaint_after`.
    pub fn frame(&mut self, core: &mut Core) -> Option<Duration> {
        let wanted = core.state().prefs.prefs.allow_agents || self.developer.is_some();
        if !wanted {
            self.failed = false;
            self.probe = None;
            self.hub.set_error(None);
            self.stop();
            return None;
        }
        if self.server.is_none() && !self.failed {
            self.start_when_clear();
        }
        self.server.as_mut().and_then(|server| server.pump(core))
    }

    fn start_when_clear(&mut self) {
        let Some(probe) = &self.probe else {
            let (done, probe) = std::sync::mpsc::channel();
            let folder = self.folder.clone();
            let waker = self.waker.clone();
            self.runtime.spawn_blocking(move || {
                let _ = done.send(ControlServer::clear_stale(&folder));
                waker();
            });
            self.probe = Some(probe);
            return;
        };
        let cleared = match probe.try_recv() {
            Err(TryRecvError::Empty) => return,
            Ok(result) => result,
            Err(TryRecvError::Disconnected) => Err(io::Error::other("the check stopped")),
        };
        self.probe = None;
        let started = cleared.and_then(|()| {
            let port = self.developer.unwrap_or(0);
            ControlServer::start_reporting(
                &self.runtime,
                &self.folder,
                port,
                self.waker.clone(),
                openspindle_present::reason_text,
                Some(self.hub.clone()),
            )
        });
        match started {
            Ok(server) => self.server = Some(server),
            Err(error) => {
                log::error!("The control channel did not start: {error}");
                self.hub.set_error(Some(format!("The control channel did not start: {error}")));
                self.failed = true;
            }
        }
    }

    /// Stops the channel, which drops every agent's connection.
    pub fn stop(&mut self) {
        if let Some(mut server) = self.server.take() {
            server.stop();
        }
    }
}
