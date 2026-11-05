//! The other end of the control channel, for tools: several calls in flight on one connection,
//! each started now and answered by a later poll, so a Stop never queues behind a wait.
//!
//! A call that never left is `NotRun` and safe to send again. A call that left without an answer
//! is `MayHaveRun`: when the connection closes or the answer does not come in time, the client
//! sends a read again once (on a fresh connection when the old one closed), and never a command.
//! A call whose answer does not come in time is dropped in the app first.

use std::collections::{HashMap, VecDeque};
use std::io::{Read, Write};
use std::net::{Shutdown, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use openspindle_rpc::Frame;
use serde_json::{Value, json};

use crate::calls::{CallError, ErrorCode, WAIT_MAX};
use crate::endpoint::Endpoint;
use crate::pending::{Answered, Started, Ticket, Tickets};
use crate::wire;

/// How long a call other than a wait gets for its answer.
const ANSWER_WITHIN: Duration = Duration::from_secs(30);
/// How long connecting gets.
const CONNECT_WITHIN: Duration = Duration::from_secs(5);
/// How often, and how far apart, connecting is tried again while the app is not answering: it
/// may be restarting, its token file gone or written again with a new port.
const CONNECT_TRIES: u32 = 5;
const CONNECT_PAUSE: Duration = Duration::from_millis(500);

/// The calls that only read: sent again once after a lost answer.
const READS: &[&str] = &["commands.list", "inspect", "wait"];

/// Why a client could not start.
#[derive(Debug, thiserror::Error)]
pub enum ClientError {
    /// The token file could not be read: the app is not running with its control channel on.
    #[error("OpenSpindle is not running, or is still starting: open it, then call again ({0})")]
    Endpoint(std::io::Error),
    /// The app did not answer on the file's port.
    #[error("OpenSpindle is not answering, or is restarting: open it, then call again ({0})")]
    Connect(std::io::Error),
    /// The app refused the hello.
    #[error("the app refused the client: {}", .0.message)]
    Hello(CallError),
}

/// What a connection's reader thread passes on, tagged with the connection it read.
enum Incoming {
    Message(u64, Value),
    Closed(u64, String),
}

/// The connection calls go out on.
struct Link {
    stream: TcpStream,
    generation: u64,
}

/// A call sent and not answered yet.
struct Pending {
    ticket: Ticket,
    method: String,
    params: Value,
    deadline: Instant,
    /// The connection it went out on.
    generation: u64,
    resent: bool,
}

/// A connection to the running app's control channel, as one named client. Each connection reads
/// the token file again: the app writes a new port and token each time it starts.
pub struct Client {
    file: PathBuf,
    name: String,
    link: Option<Link>,
    generation: u64,
    /// Every connection's reader sends here; the client keeps a sender for the next one.
    incoming_tx: mpsc::Sender<Incoming>,
    incoming: mpsc::Receiver<Incoming>,
    /// What arrived while a hello was answered, in order, for the next poll.
    backlog: VecDeque<Incoming>,
    next_id: u64,
    tickets: Tickets,
    /// The calls in flight, by rpc id.
    pending: HashMap<u64, Pending>,
    /// The answers not handed out yet.
    answered: Vec<Answered>,
}

impl Client {
    /// A client of the app whose token file is `file`, named `name`, not connected yet: its first
    /// call connects, so it starts whether or not the app is running.
    pub fn new(file: &Path, name: &str) -> Self {
        let (incoming_tx, incoming) = mpsc::channel();
        Self {
            file: file.to_owned(),
            name: name.to_owned(),
            link: None,
            generation: 0,
            incoming_tx,
            incoming,
            backlog: VecDeque::new(),
            next_id: 1,
            tickets: Tickets::default(),
            pending: HashMap::new(),
            answered: Vec::new(),
        }
    }

    /// Calls `method` with `params` and returns its answer. Calls started with
    /// [`Client::start`] stay in flight meanwhile, and their answers wait for the next poll.
    pub fn call(&mut self, method: &str, params: &Value) -> Result<Value, CallError> {
        let ticket = match self.start(method, params) {
            Started::Done(reply) => return reply,
            Started::Pending(ticket) => ticket,
        };
        loop {
            if let Some(at) = self.answered.iter().position(|(answered, _)| *answered == ticket) {
                return self.answered.remove(at).1;
            }
            if !self.pending.values().any(|pending| pending.ticket == ticket) {
                return Err(CallError {
                    code: ErrorCode::Internal,
                    message: format!("{method} was dropped before it was answered."),
                });
            }
            self.pump(ANSWER_WITHIN);
        }
    }

    /// Sends `method` with `params`: a ticket that [`Client::poll`] answers, or the error now
    /// when the call could not be sent (`NotRun`).
    pub fn start(&mut self, method: &str, params: &Value) -> Started {
        // Take what arrived first, so a connection known to be closed is replaced before the call
        // goes out on it.
        self.pump(Duration::ZERO);
        if self.link.is_none()
            && let Err(error) = self.reconnect()
        {
            return Started::Done(Err(not_run(&error.to_string())));
        }
        let ticket = self.tickets.issue();
        match self.send(ticket, method, params, false) {
            Ok(()) => Started::Pending(ticket),
            Err(error) => Started::Done(Err(error)),
        }
    }

    /// Waits up to `within` for answers, unless some are ready, and returns those that came. A
    /// lost connection and a passed deadline answer their calls here too.
    pub fn poll(&mut self, within: Duration) -> Vec<Answered> {
        let within = if self.answered.is_empty() { within } else { Duration::ZERO };
        self.pump(within);
        std::mem::take(&mut self.answered)
    }

    /// Drops the call with `ticket`: the app is told to drop it, and its answer never comes.
    pub fn cancel(&mut self, ticket: Ticket) {
        self.answered.retain(|(answered, _)| *answered != ticket);
        let Some(id) = self.pending.iter().find(|(_, pending)| pending.ticket == ticket).map(|(id, _)| *id)
        else {
            return;
        };
        if let Some(pending) = self.pending.remove(&id) {
            self.send_cancel(id, pending.generation);
        }
    }

    /// Takes what arrived, waiting up to `within` for the first when nothing has, then answers
    /// the calls whose time is up.
    fn pump(&mut self, within: Duration) {
        if self.backlog.is_empty()
            && !self.pending.is_empty()
            && let Some(event) = self.receive(within)
        {
            self.take(event);
        }
        while let Some(event) = self.backlog.pop_front().or_else(|| self.incoming.try_recv().ok()) {
            self.take(event);
        }
        self.expire();
    }

    /// The next event, waiting up to `within` and no later than the first deadline.
    fn receive(&mut self, within: Duration) -> Option<Incoming> {
        let now = Instant::now();
        let first = self.pending.values().map(|pending| pending.deadline).min();
        let within = first.map_or(within, |deadline| within.min(deadline.saturating_duration_since(now)));
        self.incoming.recv_timeout(within).ok()
    }

    fn take(&mut self, event: Incoming) {
        match event {
            Incoming::Message(_, message) => self.answer(&message),
            Incoming::Closed(generation, why) => self.closed(generation, &why),
        }
    }

    /// Answers the call a result or error frame is for; anything else is not for a call.
    fn answer(&mut self, message: &Value) {
        let Some(id) = message.get("id").and_then(Value::as_u64) else { return };
        let reply = match message.get("kind").and_then(Value::as_str) {
            Some("result") => Ok(message.get("result").cloned().unwrap_or(Value::Null)),
            Some("error") => Err(wire::from_rpc(message.get("error").unwrap_or(&Value::Null))),
            _ => return,
        };
        if let Some(pending) = self.pending.remove(&id) {
            self.answered.push((pending.ticket, reply));
        }
    }

    /// Connection `generation` closed: its reads go again once on a fresh connection, and the
    /// rest may have run.
    fn closed(&mut self, generation: u64, why: &str) {
        if self.link.as_ref().is_some_and(|link| link.generation == generation) {
            self.drop_link();
        }
        let mut lost: Vec<u64> =
            self.pending.iter().filter(|(_, p)| p.generation == generation).map(|(id, _)| *id).collect();
        lost.sort_unstable();
        for id in lost {
            if let Some(pending) = self.pending.remove(&id) {
                self.lost(pending, why);
            }
        }
    }

    /// Answers the calls whose time is up and tells the app to drop them; a read goes again once.
    fn expire(&mut self) {
        let now = Instant::now();
        let mut late: Vec<u64> =
            self.pending.iter().filter(|(_, p)| p.deadline <= now).map(|(id, _)| *id).collect();
        late.sort_unstable();
        for id in late {
            let Some(pending) = self.pending.remove(&id) else { continue };
            self.send_cancel(id, pending.generation);
            let why = format!("none within {} s", within(&pending.method).as_secs());
            self.lost(pending, &why);
        }
    }

    /// A call whose answer was lost: a read not sent again yet goes again once, on the open
    /// connection or a fresh one; anything else may have run.
    fn lost(&mut self, pending: Pending, why: &str) {
        if pending.resent || !READS.contains(&pending.method.as_str()) {
            self.answered.push((pending.ticket, Err(may_have_run(&pending.method, why))));
            return;
        }
        if self.link.is_none()
            && let Err(error) = self.reconnect()
        {
            self.answered.push((pending.ticket, Err(not_run(&error.to_string()))));
            return;
        }
        if let Err(error) = self.send(pending.ticket, &pending.method, &pending.params, true) {
            self.answered.push((pending.ticket, Err(error)));
        }
    }

    /// Writes the call frame on the connection and keeps the call as pending.
    fn send(&mut self, ticket: Ticket, method: &str, params: &Value, resent: bool) -> Result<(), CallError> {
        let id = self.next_id();
        let call =
            Frame::new(json!({ "rpc": 1, "kind": "call", "id": id, "method": method, "params": params }));
        let Some(link) = self.link.as_mut() else { return Err(not_run("not connected")) };
        if let Err(error) = link.stream.write_all(&wire::encode(&call)).and_then(|()| link.stream.flush()) {
            self.drop_link();
            return Err(not_run(&error.to_string()));
        }
        let pending = Pending {
            ticket,
            method: method.to_owned(),
            params: params.clone(),
            deadline: Instant::now() + within(method),
            generation: link.generation,
            resent,
        };
        self.pending.insert(id, pending);
        Ok(())
    }

    /// Tells the app to drop call `id`, if it went out on the connection still open.
    fn send_cancel(&mut self, id: u64, generation: u64) {
        let Some(link) = self.link.as_mut().filter(|link| link.generation == generation) else { return };
        let cancel = Frame::new(json!({ "rpc": 1, "kind": "cancel", "id": id }));
        if let Err(error) = link.stream.write_all(&wire::encode(&cancel)).and_then(|()| link.stream.flush()) {
            log::debug!("The control channel did not take a cancel: {error}");
        }
    }

    fn next_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    /// Opens a fresh connection with its own reader thread, and says hello on it before anything
    /// else goes out.
    /// Connects as [`Client::connect_once`] does, trying again for a moment while the app is not
    /// answering (`CONNECT_TRIES`): a restarting app removes its token file and writes a new one.
    fn reconnect(&mut self) -> Result<(), ClientError> {
        let mut tries = 1;
        loop {
            match self.connect_once() {
                Err(ClientError::Endpoint(_) | ClientError::Connect(_)) if tries < CONNECT_TRIES => {
                    tries += 1;
                    std::thread::sleep(CONNECT_PAUSE);
                }
                outcome => return outcome,
            }
        }
    }

    /// Reads the token file, connects to the port it names and says hello with its token.
    fn connect_once(&mut self) -> Result<(), ClientError> {
        self.drop_link();
        // The app as it runs now: a restarted app has a new port and token.
        let endpoint = Endpoint::read(&self.file).map_err(ClientError::Endpoint)?;
        let stream =
            TcpStream::connect_timeout(&endpoint.address(), CONNECT_WITHIN).map_err(ClientError::Connect)?;
        let _ = stream.set_nodelay(true);
        let reader = stream.try_clone().map_err(ClientError::Connect)?;
        self.generation += 1;
        let generation = self.generation;
        let incoming = self.incoming_tx.clone();
        std::thread::Builder::new()
            .name("control-client".into())
            .spawn(move || read_frames(reader, generation, &incoming))
            .map_err(ClientError::Connect)?;
        self.link = Some(Link { stream, generation });
        self.hello(generation, &endpoint.token).map_err(|error| {
            // Nothing goes out on a connection without its hello.
            self.drop_link();
            ClientError::Hello(error)
        })
    }

    /// Says hello on connection `generation` and waits for its answer. What else arrives
    /// meanwhile is kept for the next poll.
    fn hello(&mut self, generation: u64, token: &str) -> Result<(), CallError> {
        let id = self.next_id();
        let params = json!({ "token": token, "client": self.name });
        let call =
            Frame::new(json!({ "rpc": 1, "kind": "call", "id": id, "method": "hello", "params": params }));
        let Some(link) = self.link.as_mut() else { return Err(not_run("not connected")) };
        if let Err(error) = link.stream.write_all(&wire::encode(&call)).and_then(|()| link.stream.flush()) {
            return Err(not_run(&error.to_string()));
        }
        let deadline = Instant::now() + ANSWER_WITHIN;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let event = match self.incoming.recv_timeout(left) {
                Ok(event) => event,
                Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => {
                    let why = format!("none within {} s", ANSWER_WITHIN.as_secs());
                    return Err(may_have_run("hello", &why));
                }
            };
            match event {
                Incoming::Message(from, message)
                    if from == generation && message.get("id").and_then(Value::as_u64) == Some(id) =>
                {
                    match message.get("kind").and_then(Value::as_str) {
                        Some("result") => return Ok(()),
                        Some("error") => {
                            return Err(wire::from_rpc(message.get("error").unwrap_or(&Value::Null)));
                        }
                        _ => {}
                    }
                }
                Incoming::Closed(from, why) if from == generation => return Err(may_have_run("hello", &why)),
                other => self.backlog.push_back(other),
            }
        }
    }

    /// Closes the connection, which ends its reader thread.
    fn drop_link(&mut self) {
        if let Some(link) = self.link.take() {
            let _ = link.stream.shutdown(Shutdown::Both);
        }
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.drop_link();
    }
}

/// How long a call gets for its answer.
fn within(method: &str) -> Duration {
    if method == "wait" { WAIT_MAX + ANSWER_WITHIN } else { ANSWER_WITHIN }
}

fn not_run(why: &str) -> CallError {
    CallError {
        code: ErrorCode::NotRun,
        message: format!("The call did not reach the app ({why}); sending it again is safe."),
    }
}

fn may_have_run(method: &str, why: &str) -> CallError {
    CallError {
        code: ErrorCode::MayHaveRun,
        message: format!(
            "{method} was sent but no answer came ({why}). It may have run: inspect before sending it again."
        ),
    }
}

/// Reads connection `generation`'s frames into `incoming` until it closes, then says so.
fn read_frames(mut stream: TcpStream, generation: u64, incoming: &mpsc::Sender<Incoming>) {
    loop {
        match read_frame(&mut stream) {
            Ok(frame) => {
                if incoming.send(Incoming::Message(generation, frame.message)).is_err() {
                    return;
                }
            }
            Err(error) => {
                let _ = incoming.send(Incoming::Closed(generation, error.to_string()));
                return;
            }
        }
    }
}

fn read_frame(stream: &mut TcpStream) -> std::io::Result<Frame> {
    let mut prefix = [0u8; 4];
    stream.read_exact(&mut prefix)?;
    let length = wire::length(prefix)
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidData, "a frame over the limit"))?;
    let mut body = vec![0u8; length];
    stream.read_exact(&mut body)?;
    Frame::decode(&body)
        .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error.to_string()))
}
