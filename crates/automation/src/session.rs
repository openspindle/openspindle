//! A headless session: the app's core on its own runtime, answering one client's JSON calls.

use std::sync::Arc;
use std::time::Duration;

use openspindle::compose::{self, ComposeOptions, SimulatorGuard};
use openspindle_app::{AppState, Core, Origin, SystemClock, Waker};
use openspindle_control::calls::{self, Answer, CallError, ErrorCode, Wait};
use openspindle_control::{Answered, Started, Ticket, Tickets};
use serde_json::Value;
use tempfile::TempDir;
use tokio::runtime::Runtime;

/// How often a wait looks at the state again.
const WAIT_STEP: Duration = Duration::from_millis(20);
/// How long quitting waits for saves and the disconnect.
const SHUTDOWN_WITHIN: Duration = Duration::from_secs(2);

/// The app's core without a window, serving one automation client.
///
/// Every command the client sends runs as `Origin::Agent { client }`: the app refuses what only
/// the user may do and holds machine commands for the user's approval. Nothing here sends a
/// client's command as the user's.
pub struct Session {
    // Declared first so the core, whose tasks run on it, is dropped before them.
    core: Core,
    /// Held so the simulator, if the session has one, lives as long as the core.
    _simulator: SimulatorGuard,
    /// Runs the core's tasks; held so it lives as long as the core.
    _runtime: Runtime,
    /// The session's data folder, removed with it.
    _scratch: TempDir,
    origin: Origin,
    /// The waits started and not answered yet.
    pending: Vec<(Ticket, Wait)>,
    tickets: Tickets,
}

impl Session {
    /// A session for `client` on the app's composition, kept apart in a scratch folder of its
    /// own that goes with it (`ComposeOptions::scratch`): a new project on the project domain
    /// and the machine controller, with the bundled assets as the app finds them.
    pub fn new(client: &str) -> std::io::Result<Self> {
        let assets = openspindle::paths::assets().map_err(std::io::Error::other)?;
        let scratch = tempfile::Builder::new().prefix("openspindle-session-").tempdir()?;
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("automation")
            .enable_all()
            .build()?;
        let options = ComposeOptions::scratch(assets, scratch.path());
        let (composed, simulator) =
            compose::services(runtime.handle(), options).map_err(std::io::Error::other)?;
        // The session pumps the core itself, on every call and while it waits.
        let waker: Waker = Arc::new(|| {});
        let core = Core::new(composed.headless(), runtime.handle().clone(), waker, Arc::new(SystemClock));
        Ok(Self {
            core,
            _simulator: simulator,
            _runtime: runtime,
            _scratch: scratch,
            origin: Origin::Agent { client: client.to_owned() },
            pending: Vec::new(),
            tickets: Tickets::default(),
        })
    }

    /// Who the session's commands come from.
    pub fn origin(&self) -> &Origin {
        &self.origin
    }

    /// The app's state, for Rust callers.
    pub fn state(&self) -> &AppState {
        self.core.state()
    }

    /// Answers `method` with `params` (see [`calls::answer`]). A wait blocks, pumping the core;
    /// waits started with [`Session::start`] stay pending meanwhile.
    pub fn call(&mut self, method: &str, params: Value) -> Result<Value, CallError> {
        let ticket = match self.start(method, params) {
            Started::Done(reply) => return reply,
            Started::Pending(ticket) => ticket,
        };
        loop {
            self.core.pump();
            if let Some(reply) = self.answer(ticket) {
                return reply;
            }
            // The runtime's own workers run the core's tasks meanwhile.
            std::thread::sleep(WAIT_STEP);
        }
    }

    /// Starts `method` with `params`: its answer now, or a wait's ticket, which [`Session::poll`]
    /// answers once the condition holds or the time is up.
    pub fn start(&mut self, method: &str, params: Value) -> Started {
        self.core.pump();
        match calls::answer(&mut self.core, &self.origin, method, &params, openspindle::reason_text) {
            Answer::Now(reply) => Started::Done(reply),
            Answer::Wait(wait) => {
                let ticket = self.tickets.issue();
                self.pending.push((ticket, wait));
                Started::Pending(ticket)
            }
        }
    }

    /// Pumps the core once and answers the waits that are due. It never blocks.
    pub fn poll(&mut self) -> Vec<Answered> {
        self.core.pump();
        let state = self.core.state();
        let mut due = Vec::new();
        self.pending.retain(|(ticket, wait)| match wait.poll(state) {
            Some(reply) => {
                due.push((*ticket, Ok(reply)));
                false
            }
            None => true,
        });
        due
    }

    /// Drops the wait with `ticket`, unanswered.
    pub fn cancel(&mut self, ticket: Ticket) {
        self.pending.retain(|(pending, _)| *pending != ticket);
    }

    /// The answer to the wait with `ticket` once it is due, leaving the other waits pending.
    fn answer(&mut self, ticket: Ticket) -> Option<Result<Value, CallError>> {
        let Some(at) = self.pending.iter().position(|(pending, _)| *pending == ticket) else {
            return Some(Err(CallError {
                code: ErrorCode::Internal,
                message: "The wait was dropped before it was answered.".into(),
            }));
        };
        let reply = self.pending[at].1.poll(self.core.state())?;
        self.pending.remove(at);
        Some(Ok(reply))
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.core.shutdown(SHUTDOWN_WITHIN);
    }
}
