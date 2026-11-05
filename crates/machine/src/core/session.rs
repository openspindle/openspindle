//! One TCP connection: handshake and identity, event routing, the reply lease,
//! status polling and the stale-status watchdog. It holds no policy.
//!
//! The session lives on the controller's thread. Its state is borrowed only briefly and never
//! while it calls out (to the controller's events, a lease's handler, the store's waiters), so
//! those may call back into it.

use std::cell::{Cell, RefCell};
use std::future::Future;
use std::rc::{Rc, Weak};

use openspindle_machine_contract::command_rules::Identity;
use openspindle_machine_contract::console::ConsoleTone;
use openspindle_machine_contract::snapshot::{ConnectTarget, ConnectedDevice};
use openspindle_machine_contract::telemetry::{MachineState, Telemetry};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;
use tokio::time::Instant;

use crate::firmware::adapter::{
    FirmwareAdapter, FirmwareDiagnostics, FirmwareEvent, FirmwareInterpreter, InboundFrame, Line,
    OutboundFrame, Payload,
};

use super::abort::AbortSignal;
use super::errors::{MachineError, MachineErrorCode, MachineResult, connection_lost, timeout};
use super::ports::{Clock, duration_ms, sleep_ms};
use super::telemetry_store::TelemetryStore;
use super::trace::{
    ProtocolTrace, Shown, TraceDirection, console_reply, describe_inbound, describe_outbound,
};

/// How long the machine gets to identify itself once the connection is open.
const HANDSHAKE_MS: f64 = 8000.0;
/// How often connecting is tried while the machine's address does not answer, how far apart,
/// and how long each try gets: a Z1 whose Wi-Fi idles, or one the Mac has just failed to find
/// on the network, answers a moment later.
const CONNECT_TRIES: u32 = 4;
const CONNECT_PAUSE_MS: f64 = 1000.0;
const CONNECT_TRY_MS: f64 = 5000.0;
/// Polling this long without a status reply closes the connection.
const STALE_MS: f64 = 5000.0;
const POLL_MS: f64 = 1000.0;
const FAST_POLL_MS: f64 = 250.0;
/// A query unanswered this long may be repeated.
const OUTSTANDING_MS: f64 = 1500.0;
const READ_BUFFER: usize = 16 * 1024;

/// An I/O error by the code Node names it with (ECONNREFUSED), as the TS host reports them;
/// its message for errors without one.
fn error_code(error: &std::io::Error) -> String {
    use std::io::ErrorKind;
    let code = match error.kind() {
        ErrorKind::ConnectionRefused => "ECONNREFUSED",
        ErrorKind::ConnectionReset => "ECONNRESET",
        ErrorKind::ConnectionAborted => "ECONNABORTED",
        ErrorKind::BrokenPipe => "EPIPE",
        ErrorKind::TimedOut => "ETIMEDOUT",
        ErrorKind::HostUnreachable => "EHOSTUNREACH",
        ErrorKind::NetworkUnreachable => "ENETUNREACH",
        ErrorKind::NetworkDown => "ENETDOWN",
        ErrorKind::AddrNotAvailable => "EADDRNOTAVAIL",
        ErrorKind::NotFound => "ENOTFOUND",
        _ => return error.to_string(),
    };
    code.to_owned()
}

/// Whether connecting failed the way an address that answers a moment later fails.
fn try_again(error: &std::io::Error) -> bool {
    use std::io::ErrorKind;
    matches!(error.kind(), ErrorKind::HostUnreachable | ErrorKind::NetworkUnreachable | ErrorKind::TimedOut)
}

/// Connects to `target`, trying again while its address does not answer (`CONNECT_TRIES`).
async fn connect(target: &ConnectTarget) -> std::io::Result<TcpStream> {
    let mut tries = 1;
    loop {
        let attempt = TcpStream::connect((target.host.as_str(), target.port));
        let error = match tokio::time::timeout(duration_ms(CONNECT_TRY_MS), attempt).await {
            Ok(Ok(stream)) => return Ok(stream),
            Ok(Err(error)) => error,
            Err(_) => std::io::Error::from(std::io::ErrorKind::TimedOut),
        };
        if tries >= CONNECT_TRIES || !try_again(&error) {
            return Err(error);
        }
        tries += 1;
        sleep_ms(CONNECT_PAUSE_MS).await;
    }
}

/// Why a connection did not open, after its tries. macOS refuses the local network to an app the
/// user has not let use it, and the refusal reads as an unreachable host, so the message says
/// where to allow it.
fn not_connected(target: &ConnectTarget, error: &std::io::Error) -> String {
    let (host, port) = (&target.host, target.port);
    if error.kind() == std::io::ErrorKind::HostUnreachable && cfg!(target_os = "macos") {
        return format!(
            "Could not reach {host}:{port}. Check that the machine is on this network and that OpenSpindle may use the local network: System Settings › Privacy & Security › Local Network."
        );
    }
    format!("Could not connect to {host}:{port} ({}).", error_code(error))
}

/// Why an open connection failed.
fn failed(error: &std::io::Error) -> String {
    format!("The machine connection failed ({}).", error_code(error))
}

/// Everything an operation may receive while it holds the reply lease.
#[derive(Debug, Clone, PartialEq)]
pub enum ReplyEvent {
    Line(Line),
    ConfigLine(String),
    ConfigError,
    Transfer(InboundFrame),
}

impl ReplyEvent {
    pub fn line(&self) -> Option<&Line> {
        match self {
            Self::Line(line) => Some(line),
            _ => None,
        }
    }
}

/// A reply handler's verdict: finish with a value or error, or keep listening.
pub enum ReplyVerdict<T> {
    Done(T),
    Fail(MachineError),
    Consumed,
    Ignored,
}

pub struct ReplyOptions {
    pub timeout_ms: f64,
    pub timeout_message: String,
    pub signal: AbortSignal,
    /// Each consumed event restarts the timeout (per-step deadlines).
    pub rearm: bool,
    /// The app asks on its own (clock, configuration, readiness): the console shows neither the
    /// frames nor the replies.
    pub quiet: bool,
}

impl ReplyOptions {
    pub fn new(timeout_ms: f64, timeout_message: impl Into<String>, signal: &AbortSignal) -> Self {
        Self {
            timeout_ms,
            timeout_message: timeout_message.into(),
            signal: signal.clone(),
            rearm: false,
            quiet: false,
        }
    }

    pub fn rearm(mut self) -> Self {
        self.rearm = true;
        self
    }

    pub fn quiet(mut self) -> Self {
        self.quiet = true;
        self
    }
}

/// What handling an event did to the lease.
enum LeaseStep {
    Ignored,
    Consumed,
    Finished,
}

struct Lease {
    id: u64,
    quiet: bool,
    handle: Box<dyn FnMut(&ReplyEvent) -> LeaseStep>,
    fail: Box<dyn FnOnce(MachineError)>,
}

type Accept = Box<dyn Fn(&ReplyEvent) -> bool>;

struct Drain {
    until: f64,
    accept: Accept,
}

/// What the session tells its controller.
pub trait SessionEvents {
    fn identified(&self, device: &ConnectedDevice, identity: &Identity);
    fn status(&self, telemetry: &Telemetry);
    /// Lines no lease claimed: job evidence, unsolicited reports.
    fn line(&self, line: &Line);
    fn tick(&self, now: f64);
    fn closed(&self, error: Option<&str>);
}

/// The latest diagnostic reply and its order.
#[derive(Debug, Clone)]
pub struct Diagnostics {
    pub sequence: u64,
    pub telemetry: FirmwareDiagnostics,
}

struct State {
    diagnostics: Option<Diagnostics>,
    identity: Option<Identity>,
    identity_reply_state: Option<MachineState>,
    device: Option<ConnectedDevice>,
    closed: bool,
    fast_polling: bool,
    boosts: u32,
    suspensions: u32,
    lease: Option<Lease>,
    next_lease: u64,
    drain: Option<Drain>,
    outstanding_since: Option<f64>,
    /// How long polling has gone without a status reply, in poll intervals rather than clock
    /// time: while the host does not run (the computer asleep), it neither polls nor reads
    /// replies, so that time is no silence of the device's.
    silent_ms: f64,
    tasks: Vec<JoinHandle<()>>,
}

pub struct MachineSession {
    pub store: Rc<TelemetryStore>,
    adapter: &'static dyn FirmwareAdapter,
    clock: Clock,
    events: Rc<dyn SessionEvents>,
    target: ConnectTarget,
    trace: ProtocolTrace,
    interpreter: RefCell<Box<dyn FirmwareInterpreter>>,
    writer: mpsc::UnboundedSender<Vec<u8>>,
    state: RefCell<State>,
    /// Whether the TCP connection opened, for the first queries.
    opened: Cell<bool>,
}

impl MachineSession {
    /// Connects to `target` and starts the handshake; the events report how it goes.
    pub fn connect(
        adapter: &'static dyn FirmwareAdapter,
        clock: Clock,
        target: ConnectTarget,
        events: Rc<dyn SessionEvents>,
        trace: ProtocolTrace,
    ) -> Rc<Self> {
        trace.note(&format!("Connecting to {}:{}", target.host, target.port));
        let (writer, outgoing) = mpsc::unbounded_channel();
        let session = Rc::new(Self {
            store: TelemetryStore::new(),
            adapter,
            clock,
            events,
            target,
            trace,
            interpreter: RefCell::new(adapter.create_interpreter()),
            writer,
            state: RefCell::new(State {
                diagnostics: None,
                identity: None,
                identity_reply_state: None,
                device: None,
                closed: false,
                fast_polling: false,
                boosts: 0,
                suspensions: 0,
                lease: None,
                next_lease: 0,
                drain: None,
                outstanding_since: None,
                silent_ms: 0.0,
                tasks: vec![],
            }),
            opened: Cell::new(false),
        });
        let connection = tokio::task::spawn_local(Self::run(Rc::downgrade(&session), outgoing));
        session.state.borrow_mut().tasks.push(connection);
        session
    }

    /// Opens the connection, then writes what is sent and reads what arrives until it closes.
    async fn run(session: Weak<Self>, mut outgoing: mpsc::UnboundedReceiver<Vec<u8>>) {
        let Some(target) = session.upgrade().map(|session| session.target.clone()) else { return };
        let stream = match connect(&target).await {
            Ok(stream) => stream,
            Err(error) => {
                if let Some(session) = session.upgrade() {
                    session.close(Some(&not_connected(&target, &error)));
                }
                return;
            }
        };
        let _ = stream.set_nodelay(true);
        let keepalive = socket2::TcpKeepalive::new().with_time(std::time::Duration::from_secs(1));
        let _ = socket2::SockRef::from(&stream).set_tcp_keepalive(&keepalive);
        let (mut reader, mut writer) = stream.into_split();
        if let Some(session) = session.upgrade() {
            let handshake = {
                let session = Rc::downgrade(&session);
                tokio::task::spawn_local(async move {
                    sleep_ms(HANDSHAKE_MS).await;
                    if let Some(session) = session.upgrade()
                        && session.device().is_none()
                    {
                        session.close(Some("Timed out verifying the machine."));
                    }
                })
            };
            session.state.borrow_mut().tasks.push(handshake);
            session.opened.set(true);
            session.open();
        }
        let writes = {
            let session = session.clone();
            tokio::task::spawn_local(async move {
                while let Some(bytes) = outgoing.recv().await {
                    if let Err(error) = writer.write_all(&bytes).await {
                        if let Some(session) = session.upgrade() {
                            session.close(Some(&failed(&error)));
                        }
                        return;
                    }
                }
            })
        };
        if let Some(session) = session.upgrade() {
            session.state.borrow_mut().tasks.push(writes);
        }
        let mut buffer = vec![0u8; READ_BUFFER];
        loop {
            let read = reader.read(&mut buffer).await;
            let Some(session) = session.upgrade() else { return };
            match read {
                Ok(0) => {
                    session.close(Some("The machine closed the connection."));
                    return;
                }
                Ok(count) => session.receive(buffer.get(..count).unwrap_or_default()),
                Err(error) => {
                    session.close(Some(&failed(&error)));
                    return;
                }
            }
            if session.is_closed() {
                return;
            }
        }
    }

    fn open(self: &Rc<Self>) {
        if self.is_closed() {
            return;
        }
        let _ = self.send_quiet(&self.adapter.identity_query());
        self.request_status(true);
        let poll = {
            let session = Rc::downgrade(self);
            tokio::task::spawn_local(async move { Self::poll(session).await })
        };
        self.state.borrow_mut().tasks.push(poll);
    }

    pub fn target(&self) -> &ConnectTarget {
        &self.target
    }

    pub fn adapter(&self) -> &'static dyn FirmwareAdapter {
        self.adapter
    }

    pub fn is_closed(&self) -> bool {
        self.state.borrow().closed
    }

    pub fn ready(&self) -> bool {
        let state = self.state.borrow();
        !state.closed && state.device.is_some()
    }

    pub fn device(&self) -> Option<ConnectedDevice> {
        self.state.borrow().device.clone()
    }

    pub fn identity(&self) -> Option<Identity> {
        self.state.borrow().identity.clone()
    }

    /// State from the controller's model reply, rather than a bridge status report.
    pub fn identity_reply_state(&self) -> Option<MachineState> {
        self.state.borrow().identity_reply_state
    }

    /// Latest diagnostic reply and its order, independent of cached ordinary status.
    pub fn diagnostics(&self) -> Option<Diagnostics> {
        self.state.borrow().diagnostics.clone()
    }

    pub fn telemetry(&self) -> Option<Telemetry> {
        self.store.telemetry()
    }

    /// The job monitor wants the fast rate (starting, finishing, cleaning).
    pub fn set_fast_polling(&self, fast: bool) {
        self.state.borrow_mut().fast_polling = fast;
    }

    pub fn send(&self, frame: &OutboundFrame) -> MachineResult<()> {
        self.write(frame, true)
    }

    /// A frame the app sends on its own: the trace keeps it, the console does not show it.
    pub fn send_quiet(&self, frame: &OutboundFrame) -> MachineResult<()> {
        self.write(frame, false)
    }

    /// Diagnostics then status, so fresh diagnostics merge into the status that follows.
    pub fn request_status(&self, force: bool) {
        let now = (self.clock)();
        {
            let mut state = self.state.borrow_mut();
            if state.closed || state.suspensions > 0 {
                return;
            }
            if !force && state.outstanding_since.is_some_and(|since| now - since < OUTSTANDING_MS) {
                return;
            }
            state.outstanding_since = Some(now);
        }
        let _ = self.write(&self.adapter.diagnostics_query(), false);
        let _ = self.write(&self.adapter.status_query(), false);
    }

    /// Fast polling while an operation verifies its effect, until the boost is dropped.
    pub fn boost_polling(self: &Rc<Self>) -> PollingBoost {
        self.state.borrow_mut().boosts += 1;
        PollingBoost { session: self.clone() }
    }

    /// Transfers own the link: no status queries until the suspension is dropped.
    pub fn suspend_polling(self: &Rc<Self>) -> PollingSuspension {
        self.state.borrow_mut().suspensions += 1;
        PollingSuspension { session: self.clone() }
    }

    /// Takes the reply lease until the handler finishes. Only one operation may listen for
    /// replies at a time; the lease also ends on timeout, abort or close. The lease is taken
    /// before this returns.
    pub fn expect<T: 'static, H: FnMut(&ReplyEvent) -> ReplyVerdict<T> + 'static>(
        self: &Rc<Self>,
        handler: H,
        options: ReplyOptions,
    ) -> impl Future<Output = MachineResult<T>> + use<T, H> {
        self.listen(handler, options, vec![])
    }

    /// Takes the reply lease, then sends the frames whose replies the handler waits for. Nothing
    /// is sent without the lease, and a send that fails (the session closed) ends the lease with
    /// its error, so the reply always settles through the future returned.
    pub fn request<T: 'static, H: FnMut(&ReplyEvent) -> ReplyVerdict<T> + 'static>(
        self: &Rc<Self>,
        frames: Vec<OutboundFrame>,
        handler: H,
        options: ReplyOptions,
    ) -> impl Future<Output = MachineResult<T>> + use<T, H> {
        self.listen(handler, options, frames)
    }

    fn listen<T: 'static, H: FnMut(&ReplyEvent) -> ReplyVerdict<T> + 'static>(
        self: &Rc<Self>,
        mut handler: H,
        options: ReplyOptions,
        frames: Vec<OutboundFrame>,
    ) -> impl Future<Output = MachineResult<T>> + use<T, H> {
        let (settle, settled) = oneshot::channel::<MachineResult<T>>();
        let deadline = Rc::new(Cell::new(Instant::now() + duration_ms(options.timeout_ms)));
        let refusal = {
            let state = self.state.borrow();
            if state.lease.is_some() {
                Some(MachineError::new(
                    MachineErrorCode::Busy,
                    "Another machine operation is waiting for replies.",
                ))
            } else if state.closed {
                Some(connection_lost("The machine is disconnected."))
            } else if options.signal.aborted() {
                Some(options.signal.error())
            } else {
                None
            }
        };
        let lease_id = match refusal {
            Some(error) => {
                let _ = settle.send(Err(error));
                None
            }
            None => {
                let settle = Rc::new(RefCell::new(Some(settle)));
                let finish = {
                    let settle = settle.clone();
                    move |result: MachineResult<T>| {
                        if let Some(settle) = settle.borrow_mut().take() {
                            let _ = settle.send(result);
                        }
                    }
                };
                let finish = Rc::new(finish);
                let id = {
                    let mut state = self.state.borrow_mut();
                    state.next_lease += 1;
                    state.next_lease
                };
                let rearm = options.rearm.then(|| (deadline.clone(), duration_ms(options.timeout_ms)));
                let handle = {
                    let finish = finish.clone();
                    Box::new(move |event: &ReplyEvent| match handler(event) {
                        ReplyVerdict::Ignored => LeaseStep::Ignored,
                        ReplyVerdict::Consumed => {
                            if let Some((deadline, period)) = &rearm {
                                deadline.set(Instant::now() + *period);
                            }
                            LeaseStep::Consumed
                        }
                        ReplyVerdict::Done(value) => {
                            finish(Ok(value));
                            LeaseStep::Finished
                        }
                        ReplyVerdict::Fail(error) => {
                            finish(Err(error));
                            LeaseStep::Finished
                        }
                    })
                };
                let fail = Box::new(move |error: MachineError| finish(Err(error)));
                self.state.borrow_mut().lease = Some(Lease { id, quiet: options.quiet, handle, fail });
                for frame in &frames {
                    let sent = if options.quiet { self.send_quiet(frame) } else { self.send(frame) };
                    if let Err(error) = sent {
                        self.end_lease(id, Some(error));
                        break;
                    }
                }
                Some(id)
            }
        };
        let session = Rc::downgrade(self);
        let signal = options.signal;
        let timeout_message = options.timeout_message;
        async move {
            let guard = LeaseGuard { session, id: lease_id };
            let mut settled = settled;
            let result = loop {
                tokio::select! {
                    result = &mut settled => {
                        break result.unwrap_or_else(|_| Err(connection_lost("The machine is disconnected.")));
                    }
                    () = tokio::time::sleep_until(deadline.get()) => {
                        // A consumed event may have moved the deadline meanwhile.
                        if Instant::now() >= deadline.get() {
                            break Err(timeout(timeout_message.clone()));
                        }
                    }
                    reason = signal.wait() => break Err(reason),
                }
            };
            drop(guard);
            match settled.try_recv() {
                Ok(settled) if result.is_err() => settled,
                _ => result,
            }
        }
    }

    /// Ends the lease `id`, failing it with `error` when one is given and it is still waiting.
    fn end_lease(&self, id: u64, error: Option<MachineError>) {
        let lease = {
            let mut state = self.state.borrow_mut();
            if state.lease.as_ref().is_none_or(|lease| lease.id != id) {
                return;
            }
            state.lease.take()
        };
        if let (Some(lease), Some(error)) = (lease, error) {
            (lease.fail)(error);
        }
    }

    /// Swallows matching stray replies for a while (delayed acknowledgements, keyed config text).
    pub fn drain_for(&self, milliseconds: f64, accept: impl Fn(&ReplyEvent) -> bool + 'static) {
        let until = (self.clock)() + milliseconds;
        self.state.borrow_mut().drain = Some(Drain { until, accept: Box::new(accept) });
    }

    /// Swallows every stray reply for a while.
    pub fn drain_all(&self, milliseconds: f64) {
        self.drain_for(milliseconds, |_| true);
    }

    pub fn close(&self, error: Option<&str>) {
        let (tasks, lease) = {
            let mut state = self.state.borrow_mut();
            if state.closed {
                return;
            }
            state.closed = true;
            (std::mem::take(&mut state.tasks), state.lease.take())
        };
        self.trace.note(&format!("Disconnected: {}", error.unwrap_or("closed by the app")));
        // Aborting the task this runs on, if it is one of them, takes effect at its next await.
        for task in tasks {
            task.abort();
        }
        let failure = connection_lost(error.unwrap_or("The machine was disconnected."));
        if let Some(lease) = lease {
            (lease.fail)(failure.clone());
        }
        self.store.fail(&failure);
        self.events.closed(error);
    }

    /// Text frames are commands the console shows, unless they are polls; binary frames are
    /// data.
    fn write(&self, frame: &OutboundFrame, command: bool) -> MachineResult<()> {
        if self.is_closed() {
            return Err(connection_lost("The machine is disconnected."));
        }
        let shown =
            (command && matches!(frame.payload, Payload::Text(_))).then(|| Shown::tone(ConsoleTone::Plain));
        self.trace.record(TraceDirection::Sent, &describe_outbound(frame), shown);
        let bytes = self
            .adapter
            .encode(frame)
            .map_err(|error| MachineError::new(MachineErrorCode::Invalid, error.0))?;
        self.writer.send(bytes).map_err(|_| connection_lost("The machine is disconnected."))
    }

    async fn poll(session: Weak<Self>) {
        loop {
            let Some(interval) = session.upgrade().map(|session| {
                let state = session.state.borrow();
                if state.fast_polling || state.boosts > 0 { FAST_POLL_MS } else { POLL_MS }
            }) else {
                return;
            };
            sleep_ms(interval).await;
            let Some(session) = session.upgrade() else { return };
            if session.is_closed() {
                return;
            }
            let stale = {
                let mut state = session.state.borrow_mut();
                let counting = state.device.is_some() && state.suspensions == 0;
                // A poll that comes late, after the host was held up, counts one interval: its
                // query goes out now, and replies that arrived meanwhile are read next.
                if counting {
                    state.silent_ms += interval;
                }
                counting && state.silent_ms >= STALE_MS
            };
            if stale {
                session.close(Some("Machine status stopped responding. The connection was closed."));
                return;
            }
            session.request_status(false);
            session.events.tick((session.clock)());
        }
    }

    fn receive(&self, bytes: &[u8]) {
        if self.is_closed() {
            return;
        }
        let pushed = self.interpreter.borrow_mut().push(bytes, (self.clock)());
        let events = match pushed {
            Ok(events) => events,
            Err(error) => {
                self.close(Some(&error.0));
                return;
            }
        };
        for event in events {
            // Routing may close the session part-way through a chunk.
            if self.is_closed() {
                return;
            }
            self.route(event);
        }
    }

    fn route(&self, event: FirmwareEvent) {
        let quiet = self.state.borrow().lease.as_ref().is_some_and(|lease| lease.quiet);
        let shown = if quiet { None } else { console_reply(&event) };
        self.trace.record(TraceDirection::Received, &describe_inbound(&event), shown);
        match event {
            FirmwareEvent::Diagnostics { telemetry, .. } => {
                let mut state = self.state.borrow_mut();
                let sequence = state.diagnostics.as_ref().map_or(0, |diagnostics| diagnostics.sequence) + 1;
                state.diagnostics = Some(Diagnostics { sequence, telemetry });
            }
            FirmwareEvent::Status { telemetry, identity, .. } => {
                {
                    let mut state = self.state.borrow_mut();
                    state.silent_ms = 0.0;
                    state.outstanding_since = None;
                }
                if !self.identify(identity) {
                    return;
                }
                self.store.record(*telemetry.clone());
                if self.ready() {
                    self.events.status(&telemetry);
                }
                self.store.settle_waiters();
            }
            FirmwareEvent::Identity { identity, state } => {
                if self.identify(identity) {
                    self.state.borrow_mut().identity_reply_state = state;
                }
            }
            FirmwareEvent::Line(line) => {
                let event = ReplyEvent::Line(line);
                if !self.offer(&event)
                    && let ReplyEvent::Line(line) = &event
                {
                    self.events.line(line);
                }
            }
            FirmwareEvent::ConfigLine(text) => {
                self.offer(&ReplyEvent::ConfigLine(text));
            }
            FirmwareEvent::ConfigError => {
                self.offer(&ReplyEvent::ConfigError);
            }
            FirmwareEvent::Transfer(frame) => {
                self.offer(&ReplyEvent::Transfer(frame));
            }
        }
    }

    fn offer(&self, event: &ReplyEvent) -> bool {
        let lease = self.state.borrow_mut().lease.take();
        if let Some(mut lease) = lease {
            let step = (lease.handle)(event);
            match step {
                LeaseStep::Finished => return true,
                LeaseStep::Ignored | LeaseStep::Consumed => {
                    let mut state = self.state.borrow_mut();
                    if state.closed {
                        drop(state);
                        (lease.fail)(connection_lost("The machine is disconnected."));
                    } else if state.lease.is_none() {
                        state.lease = Some(lease);
                    }
                }
            }
            if matches!(step, LeaseStep::Consumed) {
                return true;
            }
        }
        let now = (self.clock)();
        let drain = self.state.borrow_mut().drain.take();
        let Some(drain) = drain else { return false };
        if now > drain.until {
            return false;
        }
        let accepted = (drain.accept)(event);
        let mut state = self.state.borrow_mut();
        if state.drain.is_none() {
            state.drain = Some(drain);
        }
        accepted
    }

    fn identify(&self, identity: Identity) -> bool {
        let known = self.state.borrow().identity.as_ref().map(|known| known.model != identity.model);
        if known == Some(true) {
            self.close(Some("The machine reported inconsistent machine models."));
            return false;
        }
        let device = {
            let mut state = self.state.borrow_mut();
            state.identity = Some(identity.clone());
            if state.device.is_some() {
                None
            } else {
                let device = ConnectedDevice {
                    name: self.target.name.clone().unwrap_or_else(|| self.target.host.clone()),
                    host: self.target.host.clone(),
                    port: self.target.port,
                    model: identity.model.clone(),
                };
                state.device = Some(device.clone());
                Some(device)
            }
        };
        if let Some(device) = device {
            self.trace.note(&format!("Connected: {} ({})", device.name, identity.model));
            self.events.identified(&device, &identity);
        }
        true
    }
}

/// Fast polling until dropped.
pub struct PollingBoost {
    session: Rc<MachineSession>,
}

impl Drop for PollingBoost {
    fn drop(&mut self) {
        let mut state = self.session.state.borrow_mut();
        state.boosts = state.boosts.saturating_sub(1);
    }
}

/// No status queries until dropped.
pub struct PollingSuspension {
    session: Rc<MachineSession>,
}

impl Drop for PollingSuspension {
    fn drop(&mut self) {
        let mut state = self.session.state.borrow_mut();
        state.suspensions = state.suspensions.saturating_sub(1);
        // The transfer had no status traffic; restart the stale window.
        state.silent_ms = 0.0;
        state.outstanding_since = None;
    }
}

/// Ends a lease when its waiting future ends or is dropped.
struct LeaseGuard {
    session: Weak<MachineSession>,
    id: Option<u64>,
}

impl Drop for LeaseGuard {
    fn drop(&mut self) {
        if let (Some(session), Some(id)) = (self.session.upgrade(), self.id) {
            session.end_lease(id, None);
        }
    }
}
