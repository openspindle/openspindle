//! The control channel the running app serves: loopback only, a token file only the user can read,
//! and each connection's origin from the client name it said hello with.
//!
//! Connections run on the app's runtime and speak `openspindle_rpc`'s protocol in length-prefixed
//! frames (`wire`). Their calls go to the UI thread, where [`ControlServer::pump`] answers them
//! against the core between frames, without blocking.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use openspindle_app::{Core, Effect, Origin, Waker, spec};
use openspindle_ports::Words;
use openspindle_rpc::{
    CallContext, Connection, ErrorCode as RpcCode, Frame, Reply, RpcError, Service, Unsubscribe,
};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::runtime::Handle;
use tokio::sync::{Notify, mpsc, oneshot, watch};
use tokio::task::JoinHandle;

use crate::agents::AgentsHub;
use crate::calls::{self, Answer, CallError, METHODS, Wait};
use crate::endpoint::{self, Endpoint};
use crate::wire;

/// Connections served at once.
const MAX_CONNECTIONS: usize = 8;
/// How often pending waits are looked at, at most.
const WAIT_CHECK: Duration = Duration::from_millis(50);
/// Calls answered per frame at most; the rest wait for the next frame, so a flood of calls
/// cannot stretch one.
const CALLS_PER_PUMP: usize = 64;
/// The quietest a revision subscription is: changes within it go out as one event.
const REVISION_COALESCE: Duration = Duration::from_millis(100);
/// The longest client name.
const MAX_CLIENT_NAME: usize = 64;
/// How long a connection waits for its hello to be answered before it reads on.
const HELLO_WITHIN: Duration = Duration::from_secs(5);

type Reply_ = oneshot::Sender<Result<Value, CallError>>;

/// A call on its way to the UI thread.
struct Request {
    origin: Origin,
    method: String,
    params: Value,
    reply: Reply_,
}

impl Request {
    /// Whether it runs a command that stops the machine.
    fn is_stop(&self) -> bool {
        self.method == "command.run"
            && self.params.get("id").and_then(Value::as_str).and_then(spec).map(|spec| spec.effect)
                == Some(Effect::Stop)
    }
}

/// The channel, owned by the app on its UI thread.
pub struct ControlServer {
    requests: mpsc::UnboundedReceiver<Request>,
    waits: Vec<(Wait, Reply_)>,
    revision: watch::Sender<u64>,
    listener: JoinHandle<()>,
    file: PathBuf,
    address: SocketAddr,
    stopped: bool,
    hub: Option<Arc<AgentsHub>>,
    /// How replies word reasons: as the user's views do.
    words: Words,
}

impl ControlServer {
    /// Clears the way for the channel in `folder`: removes a stale token file, and fails when
    /// another app's channel still answers there. It may wait up to 300 ms on that answer, so the
    /// app calls it before its window opens; [`ControlServer::start`] calls it again, at once.
    pub fn clear_stale(folder: &Path) -> std::io::Result<()> {
        endpoint::clear_stale(&endpoint::path_in(folder))
    }

    /// Starts listening on 127.0.0.1:`port` (any free port for 0) and writes the token file into
    /// `folder`, the app's data folder. `waker` wakes the UI thread when a call arrives. Fails
    /// when another app's channel is still running there, or the port is taken.
    pub fn start(
        runtime: &Handle,
        folder: &Path,
        port: u16,
        waker: Waker,
        words: Words,
    ) -> std::io::Result<Self> {
        Self::start_reporting(runtime, folder, port, waker, words, None)
    }

    /// As [`ControlServer::start`], telling `hub` where it listens and which clients are
    /// connected, for the app's Agents dialog.
    pub fn start_reporting(
        runtime: &Handle,
        folder: &Path,
        port: u16,
        waker: Waker,
        words: Words,
        hub: Option<Arc<AgentsHub>>,
    ) -> std::io::Result<Self> {
        let file = endpoint::path_in(folder);
        endpoint::clear_stale(&file)?;
        let std_listener = std::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], port)))?;
        std_listener.set_nonblocking(true)?;
        let address = std_listener.local_addr()?;
        let token = endpoint::token()?;
        let endpoint = Endpoint {
            host: "127.0.0.1".into(),
            port: address.port(),
            token: token.clone(),
            pid: std::process::id(),
        };
        endpoint.write_new(&file)?;
        let listener = {
            let _entered = runtime.enter();
            TcpListener::from_std(std_listener)
        };
        let listener = match listener {
            Ok(listener) => listener,
            Err(error) => {
                let _ = std::fs::remove_file(&file);
                return Err(error);
            }
        };
        let (requests_tx, requests) = mpsc::unbounded_channel();
        let (revision, revision_rx) = watch::channel(0);
        let shared = Arc::new(Shared {
            token,
            requests: requests_tx,
            waker,
            revision: revision_rx,
            connections: AtomicUsize::new(0),
            runtime: runtime.clone(),
            hub: hub.clone(),
        });
        let listener = runtime.spawn(accept(listener, shared));
        log::info!("Control channel on {address}; its token is in {}", file.display());
        if let Some(hub) = &hub {
            hub.set_listening(Some(address.port()));
        }
        Ok(Self {
            requests,
            waits: Vec::new(),
            revision,
            listener,
            file,
            address,
            stopped: false,
            hub,
            words,
        })
    }

    /// Where it listens.
    pub fn address(&self) -> SocketAddr {
        self.address
    }

    /// The token file.
    pub fn file(&self) -> &Path {
        &self.file
    }

    /// Answers the calls that arrived and the waits that are due, against `core`, on the UI
    /// thread, at most [`CALLS_PER_PUMP`] calls a frame, a Stop among them first. It never blocks.
    /// Returns when it wants to look again (calls are left over, or a wait is pending), for the
    /// app's `request_repaint_after`.
    pub fn pump(&mut self, core: &mut Core) -> Option<Duration> {
        let mut taken = Vec::new();
        while taken.len() < CALLS_PER_PUMP {
            let Ok(request) = self.requests.try_recv() else { break };
            taken.push(request);
        }
        let more = taken.len() == CALLS_PER_PUMP && !self.requests.is_empty();
        // Stop goes first: a Stop queued behind other calls in this frame is answered before them,
        // and the rest keep their order.
        let (stops, rest): (Vec<Request>, Vec<Request>) = taken.into_iter().partition(Request::is_stop);
        for request in stops.into_iter().chain(rest) {
            if request.reply.is_closed() {
                // The caller cancelled or left before it was its turn.
                continue;
            }
            match calls::answer(core, &request.origin, &request.method, &request.params, self.words) {
                Answer::Now(reply) => {
                    let _ = request.reply.send(reply);
                }
                Answer::Wait(wait) => self.waits.push((wait, request.reply)),
            }
        }
        let state = core.state();
        let waits = std::mem::take(&mut self.waits);
        for (wait, reply) in waits {
            if reply.is_closed() {
                continue;
            }
            match wait.poll(state) {
                Some(value) => {
                    let _ = reply.send(Ok(value));
                }
                None => self.waits.push((wait, reply)),
            }
        }
        self.revision.send_if_modified(|revision| {
            let changed = *revision != state.revision;
            *revision = state.revision;
            changed
        });
        if more {
            // Calls are left over: the next frame takes them at once.
            return Some(Duration::ZERO);
        }
        let now = Instant::now();
        self.waits
            .iter()
            .map(|(wait, _)| wait.deadline().saturating_duration_since(now).min(WAIT_CHECK))
            .min()
    }

    /// Stops listening, ends every connection and removes the token file.
    pub fn stop(&mut self) {
        if self.stopped {
            return;
        }
        self.stopped = true;
        self.listener.abort();
        self.requests.close();
        self.waits.clear();
        if let Some(hub) = &self.hub {
            hub.set_listening(None);
        }
        match std::fs::remove_file(&self.file) {
            Ok(()) => log::info!("Control channel stopped"),
            Err(error) => {
                log::warn!("The control file {} could not be removed: {error}", self.file.display())
            }
        }
    }
}

impl Drop for ControlServer {
    fn drop(&mut self) {
        self.stop();
    }
}

/// What every connection shares.
struct Shared {
    token: String,
    requests: mpsc::UnboundedSender<Request>,
    waker: Waker,
    revision: watch::Receiver<u64>,
    connections: AtomicUsize,
    runtime: Handle,
    hub: Option<Arc<AgentsHub>>,
}

async fn accept(listener: TcpListener, shared: Arc<Shared>) {
    let mut connections = tokio::task::JoinSet::new();
    loop {
        let (stream, peer) = match listener.accept().await {
            Ok(accepted) => accepted,
            Err(error) => {
                log::warn!("The control channel could not take a connection: {error}");
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            }
        };
        if !peer.ip().is_loopback() {
            continue;
        }
        if shared.connections.load(Ordering::SeqCst) >= MAX_CONNECTIONS {
            log::warn!("The control channel refused {peer}: {MAX_CONNECTIONS} connections are open");
            continue;
        }
        shared.connections.fetch_add(1, Ordering::SeqCst);
        let shared = shared.clone();
        // Aborting the listener drops the set, which ends every connection.
        connections.spawn(async move {
            serve(stream, &shared).await;
            shared.connections.fetch_sub(1, Ordering::SeqCst);
        });
        while connections.try_join_next().is_some() {}
    }
}

/// Serves one connection until the peer leaves, its stream breaks, or it fails to say hello.
async fn serve(stream: TcpStream, shared: &Arc<Shared>) {
    let (mut reader, mut writer) = stream.into_split();
    let (out_tx, mut out_rx) = mpsc::unbounded_channel::<Frame>();
    let origin: Arc<Mutex<Option<Origin>>> = Arc::new(Mutex::new(None));
    let hello_done = Arc::new(Notify::new());
    let connection = Connection::new(Arc::new(service(shared, &origin, &hello_done)), move |frame| {
        let _ = out_tx.send(frame);
    });
    let writing = async {
        while let Some(frame) = out_rx.recv().await {
            if writer.write_all(&wire::encode(&frame)).await.is_err() {
                break;
            }
        }
    };
    let reading = async {
        loop {
            let mut prefix = [0u8; 4];
            if reader.read_exact(&mut prefix).await.is_err() {
                break;
            }
            let Some(length) = wire::length(prefix) else {
                log::warn!("A control client sent a frame over {} bytes", wire::MAX_FRAME);
                break;
            };
            let mut body = vec![0u8; length];
            if reader.read_exact(&mut body).await.is_err() {
                break;
            }
            match Frame::decode(&body) {
                Ok(frame) => {
                    let message = &frame.message;
                    let hello = message.get("kind") == Some(&json!("call"))
                        && message.get("method") == Some(&json!("hello"));
                    connection.receive(frame);
                    // rpc serves calls concurrently: a call right behind hello would race it, so
                    // nothing more is read until hello is answered.
                    if hello {
                        let _ = tokio::time::timeout(HELLO_WITHIN, hello_done.notified()).await;
                    }
                }
                Err(error) => {
                    log::warn!("A control client sent a broken frame: {error}");
                    break;
                }
            }
            if connection.is_closed() {
                break;
            }
        }
    };
    tokio::select! {
        () = reading => {}
        () = writing => {}
    }
    connection.close();
    if let Some(Origin::Agent { client }) = lock(&origin).take() {
        log::info!("Control client {client} left");
        if let Some(hub) = &shared.hub {
            hub.client_left(&client);
        }
    }
}

fn lock(origin: &Mutex<Option<Origin>>) -> std::sync::MutexGuard<'_, Option<Origin>> {
    origin.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// One connection's methods: `hello` first, then the calls, each sent to the UI thread as the
/// origin hello set; and the `revision` event.
fn service(shared: &Arc<Shared>, origin: &Arc<Mutex<Option<Origin>>>, hello_done: &Arc<Notify>) -> Service {
    let hello = {
        let shared = shared.clone();
        let origin = origin.clone();
        let hello_done = hello_done.clone();
        move |params: openspindle_rpc::Params, _context: CallContext| {
            let result = say_hello(&shared, &origin, &params);
            hello_done.notify_one();
            async move { result }
        }
    };
    let mut service = Service::new().method("hello", hello);
    for method in METHODS {
        let shared = shared.clone();
        let origin = origin.clone();
        service = service.method(method, move |params: openspindle_rpc::Params, context: CallContext| {
            let shared = shared.clone();
            let who = lock(&origin).clone();
            async move { forward(&shared, who, method, params, context).await }
        });
    }
    let revision = {
        let shared = shared.clone();
        let origin = origin.clone();
        move |_params, emitter: openspindle_rpc::Emitter, _context: CallContext| {
            if lock(&origin).is_none() {
                return Err(not_hello());
            }
            let mut changes = shared.revision.clone();
            let task = shared.runtime.spawn(async move {
                let first = *changes.borrow_and_update();
                if !emitter.emit(json!({ "revision": first })) {
                    return;
                }
                while changes.changed().await.is_ok() {
                    tokio::time::sleep(REVISION_COALESCE).await;
                    let latest = *changes.borrow_and_update();
                    if !emitter.emit(json!({ "revision": latest })) {
                        return;
                    }
                }
            });
            Ok(Unsubscribe::new(move || task.abort()))
        }
    };
    service.event("revision", revision)
}

fn say_hello(
    shared: &Shared,
    origin: &Mutex<Option<Origin>>,
    params: &openspindle_rpc::Params,
) -> Result<Reply, RpcError> {
    let params: Value = params.parse("hello")?;
    let token = params.get("token").and_then(Value::as_str).unwrap_or_default();
    if !endpoint::same_token(token, &shared.token) {
        log::warn!("A control client gave a wrong token");
        return Err(RpcError::new(
            RpcCode::PermissionDenied,
            "The token is not this app's: read it from control.json.",
        ));
    }
    let client = params.get("client").and_then(Value::as_str).unwrap_or_default().trim();
    let fits = !client.is_empty()
        && client.len() <= MAX_CLIENT_NAME
        && client.chars().all(|c| c.is_alphanumeric() || " ._-".contains(c));
    if !fits {
        return Err(RpcError::invalid_params(format!(
            "Name the client in up to {MAX_CLIENT_NAME} letters, digits, spaces, dots, dashes or underscores."
        )));
    }
    let mut slot = lock(origin);
    if slot.is_some() {
        return Err(RpcError::new(RpcCode::Conflict, "This connection has said hello already."));
    }
    log::info!("Control client {client} connected");
    *slot = Some(Origin::Agent { client: client.to_owned() });
    if let Some(hub) = &shared.hub {
        hub.client_joined(client);
    }
    Reply::json(json!({ "server": "openspindle", "version": env!("CARGO_PKG_VERSION"), "methods": METHODS }))
}

fn not_hello() -> RpcError {
    RpcError::new(RpcCode::PermissionDenied, "Say hello with the token from control.json first.")
}

/// Sends a call to the UI thread and waits for its answer, or for the caller to cancel.
async fn forward(
    shared: &Shared,
    origin: Option<Origin>,
    method: &str,
    params: openspindle_rpc::Params,
    context: CallContext,
) -> Result<Reply, RpcError> {
    let Some(origin) = origin else { return Err(not_hello()) };
    let params: Value = params.parse(method)?;
    let (reply, answer) = oneshot::channel();
    let request = Request { origin, method: method.to_owned(), params, reply };
    if shared.requests.send(request).is_err() {
        return Err(RpcError::unavailable("The app is closing."));
    }
    (shared.waker)();
    tokio::select! {
        answer = answer => match answer {
            Ok(Ok(value)) => Reply::json(value),
            Ok(Err(error)) => Err(wire::to_rpc(error)),
            Err(_) => Err(RpcError::unavailable("The app is closing.")),
        },
        () = context.cancelled() => Err(RpcError::cancelled()),
    }
}
