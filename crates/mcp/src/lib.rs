//! An MCP server for OpenSpindle: JSON-RPC lines in, JSON-RPC lines out, over a [`Backend`]
//! that answers the automation calls (`commands.list`, `command.run`, `inspect`, `wait`).
//!
//! Commands are split into tools by what they do, so a client sees from each tool's annotations
//! what it risks: `view_command` only changes the view, `edit_command` changes the project
//! undoably, `file_command` reads or writes files, `request_machine_command` asks the user to
//! let the machine move, and `stop_machine` stops it, always. The annotations come from the
//! app's `Effect`, never from a command's name.
//!
//! It speaks the 2026-07-28 protocol (`server/discover`, the version in each request's `_meta`)
//! and the earlier `initialize` handshake.
//!
//! A tool call or resource read the backend cannot answer at once (a wait) stays pending while
//! later lines are read and answered, so Stop and `inspect` never queue behind a wait. Answers can
//! come out of order; `notifications/cancelled` drops a pending call.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::todo)]

mod tools;

use std::time::Duration;

use openspindle_automation::{Answered, CallError, Session, Started, Ticket};
use openspindle_control::Client;
use serde_json::{Map, Value, json};

pub use tools::{TOOLS, ToolClass, tool_definitions};

/// The protocol versions with per-request metadata this server speaks.
pub const MODERN_VERSIONS: &[&str] = &["2026-07-28"];
/// The versions with an `initialize` handshake it speaks, newest first.
pub const LEGACY_VERSIONS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26"];
/// The longest line it reads, bytes.
pub const MAX_LINE: usize = 16 * 1024 * 1024;

const VERSION_KEY: &str = "io.modelcontextprotocol/protocolVersion";
const UNSUPPORTED_VERSION: i64 = -32022;
/// How long a blocking [`Server::handle`] waits on the backend at a time.
const POLL_STEP: Duration = Duration::from_millis(20);

/// What answers the automation calls: a headless session, or the running app.
///
/// A call is started and, when it cannot be answered at once, answered by a later poll; a
/// backend that answers everything at once needs only `call`.
pub trait Backend {
    fn call(&mut self, method: &str, params: Value) -> Result<Value, CallError>;

    /// Starts `method` with `params`: its answer now, or a ticket a later poll answers.
    fn start(&mut self, method: &str, params: Value) -> Started {
        Started::Done(self.call(method, params))
    }

    /// The answers that came, waiting up to `within` when none has.
    fn poll(&mut self, _within: Duration) -> Vec<Answered> {
        Vec::new()
    }

    /// Drops the call with `ticket`; its answer never comes.
    fn cancel(&mut self, _ticket: Ticket) {}
}

impl Backend for Session {
    fn call(&mut self, method: &str, params: Value) -> Result<Value, CallError> {
        Session::call(self, method, params)
    }

    fn start(&mut self, method: &str, params: Value) -> Started {
        Session::start(self, method, params)
    }

    fn poll(&mut self, within: Duration) -> Vec<Answered> {
        let due = Session::poll(self);
        if !due.is_empty() || within.is_zero() {
            return due;
        }
        // The runtime's own workers run the core's tasks meanwhile.
        std::thread::sleep(within);
        Session::poll(self)
    }

    fn cancel(&mut self, ticket: Ticket) {
        Session::cancel(self, ticket);
    }
}

/// The running app, through its control channel.
impl Backend for Client {
    fn call(&mut self, method: &str, params: Value) -> Result<Value, CallError> {
        Client::call(self, method, &params)
    }

    fn start(&mut self, method: &str, params: Value) -> Started {
        Client::start(self, method, &params)
    }

    fn poll(&mut self, within: Duration) -> Vec<Answered> {
        Client::poll(self, within)
    }

    fn cancel(&mut self, ticket: Ticket) {
        Client::cancel(self, ticket);
    }
}

/// The conventions a model reads before it uses the tools.
pub const INSTRUCTIONS: &str = "OpenSpindle prepares and runs jobs on a CNC machine (a Makera Z1). \
Units are millimetres, Z is up. Machine positions are machine coordinates; work positions are \
relative to the work offset. Setups, operations and models are named by the ids `inspect` shows.\n\
Start with `inspect` and `list_commands`. Run a command with the tool for what it does: \
view_command, edit_command, file_command or request_machine_command, each taking {id, payload}; \
list_commands gives every id, its effect, and whether it can run now and why not.\n\
Edits are undoable (`edit.undo`) and every undo step records that you made it.\n\
Only the user moves the machine: request_machine_command puts the command to the user in the \
app and returns needsApproval with a request id. Wait for it with wait {until: \"approval.answered\", \
request}, then read how it ended in inspect's `answered`. Requests expire after two minutes or \
when the machine or the program changes. stop_machine stops the machine at once, always.\n\
An outcome of `started` means sent, not done: wait for the machine to report it (job.paused, \
machine.at, task.done). The machine takes one command at a time: wait for task.done before the \
next, or it is refused. Never send a machine command again because a reply was lost; \
inspect first.";

/// The server: one backend, answering one client's lines.
pub struct Server<B> {
    backend: B,
    /// The calls the backend has not answered yet, with their request's id.
    pending: Vec<(Ticket, Value, Reply)>,
    /// Replies that came while [`Server::handle`] waited for another, for the next poll.
    ready: Vec<Value>,
}

/// What a pending call's answer becomes.
enum Reply {
    Tool,
    Resource(String),
}

/// What a request comes to: its reply now (none for a notification), or a pending call.
enum Accepted {
    Now(Option<Value>),
    Pending(Ticket),
}

/// A line as read.
enum Line {
    Empty,
    Bad(Value),
    Message(Value),
}

impl<B: Backend> Server<B> {
    pub fn new(backend: B) -> Self {
        Self { backend, pending: Vec::new(), ready: Vec::new() }
    }

    pub fn backend_mut(&mut self) -> &mut B {
        &mut self.backend
    }

    /// Answers one line, waiting for the backend when it must: the response to send, or none for
    /// a notification.
    pub fn handle_line(&mut self, line: &str) -> Option<String> {
        match read(line) {
            Line::Empty => None,
            Line::Bad(reply) => Some(reply.to_string()),
            Line::Message(message) => self.handle(message).map(|reply| reply.to_string()),
        }
    }

    /// Takes one line without waiting: the response to send now, or none for a notification or
    /// a call still pending, whose response a later [`Server::poll`] gives.
    pub fn accept_line(&mut self, line: &str) -> Option<String> {
        match read(line) {
            Line::Empty => None,
            Line::Bad(reply) => Some(reply.to_string()),
            Line::Message(message) => match self.accept(message) {
                Accepted::Now(reply) => reply.map(|reply| reply.to_string()),
                Accepted::Pending(_) => None,
            },
        }
    }

    /// The responses to pending calls that the backend answered, waiting up to `within` for them.
    pub fn poll(&mut self, within: Duration) -> Vec<String> {
        let mut replies = std::mem::take(&mut self.ready);
        if self.pending.is_empty() {
            return replies.iter().map(Value::to_string).collect();
        }
        let within = if replies.is_empty() { within } else { Duration::ZERO };
        for (ticket, answer) in self.backend.poll(within) {
            replies.extend(self.resolve(ticket, answer));
        }
        replies.iter().map(Value::to_string).collect()
    }

    /// Whether calls are pending or responses wait for a poll.
    pub fn has_pending(&self) -> bool {
        !self.pending.is_empty() || !self.ready.is_empty()
    }

    /// Answers one JSON-RPC message, waiting for the backend when it must.
    pub fn handle(&mut self, message: Value) -> Option<Value> {
        let ticket = match self.accept(message) {
            Accepted::Now(reply) => return reply,
            Accepted::Pending(ticket) => ticket,
        };
        loop {
            let mut mine = None;
            for (answered, answer) in self.backend.poll(POLL_STEP) {
                let reply = self.resolve(answered, answer);
                if answered == ticket {
                    mine = reply;
                } else {
                    self.ready.extend(reply);
                }
            }
            if mine.is_some() || !self.pending.iter().any(|(pending, _, _)| *pending == ticket) {
                return mine;
            }
        }
    }

    /// Answers a message now, or starts its backend call.
    fn accept(&mut self, message: Value) -> Accepted {
        let id = message.get("id").cloned();
        let Some(method) = message.get("method").and_then(Value::as_str) else {
            // A response or junk: nothing to answer, unless it claims to be a request.
            return Accepted::Now(id.map(|id| error(id, -32600, "Not a JSON-RPC request.", None)));
        };
        let params = message.get("params").cloned().unwrap_or(Value::Object(Map::new()));
        if method == "notifications/cancelled" {
            self.cancel(&params);
            return Accepted::Now(None);
        }
        // Notifications get no answer.
        let Some(id) = id else { return Accepted::Now(None) };
        if let Some(requested) =
            params.pointer("/_meta").and_then(|meta| meta.get(VERSION_KEY)).and_then(Value::as_str)
            && !MODERN_VERSIONS.contains(&requested)
            && !LEGACY_VERSIONS.contains(&requested)
        {
            let data = json!({ "supported": MODERN_VERSIONS, "requested": requested });
            return Accepted::Now(Some(error(
                id,
                UNSUPPORTED_VERSION,
                "Unsupported protocol version",
                Some(data),
            )));
        }
        let result = match method {
            "server/discover" => Ok(json!({
                "supportedVersions": MODERN_VERSIONS,
                "capabilities": capabilities(),
                "instructions": INSTRUCTIONS,
                "ttlMs": 3_600_000,
                "cacheScope": "public",
            })),
            "initialize" => {
                let requested = params.get("protocolVersion").and_then(Value::as_str).unwrap_or_default();
                let version =
                    LEGACY_VERSIONS.iter().find(|v| **v == requested).unwrap_or(&LEGACY_VERSIONS[0]);
                Ok(json!({
                    "protocolVersion": version,
                    "capabilities": capabilities(),
                    "serverInfo": server_info(),
                    "instructions": INSTRUCTIONS,
                }))
            }
            "ping" => Ok(json!({})),
            "tools/list" => {
                Ok(json!({ "tools": tool_definitions(), "ttlMs": 600_000, "cacheScope": "public" }))
            }
            "tools/call" => return self.call_tool(id, &params),
            "resources/list" => {
                Ok(json!({ "resources": resources(), "ttlMs": 600_000, "cacheScope": "public" }))
            }
            "resources/read" => return self.read_resource(id, &params),
            _ => Err((-32601, format!("There is no method {method:?}."))),
        };
        Accepted::Now(Some(respond(id, result)))
    }

    fn call_tool(&mut self, id: Value, params: &Value) -> Accepted {
        let Some(name) = params.get("name").and_then(Value::as_str) else {
            return Accepted::Now(Some(respond(id, Err((-32602, "Name the tool to call.".into())))));
        };
        let arguments = params.get("arguments").cloned().unwrap_or(Value::Object(Map::new()));
        let Some(tool) = tools::find(name) else {
            return Accepted::Now(Some(respond(id, Err((-32602, format!("There is no tool {name:?}."))))));
        };
        let started = match tools::request(tool, arguments) {
            Ok((method, params)) => self.backend.start(method, params),
            Err(message) => return Accepted::Now(Some(respond(id, Ok(tool_result(Err(message)))))),
        };
        self.started(id, Reply::Tool, started)
    }

    fn read_resource(&mut self, id: Value, params: &Value) -> Accepted {
        let uri = params.get("uri").and_then(Value::as_str).unwrap_or_default();
        let method = match uri {
            STATE_URI => "inspect",
            COMMANDS_URI => "commands.list",
            _ => {
                return Accepted::Now(Some(respond(
                    id,
                    Err((-32602, format!("There is no resource {uri:?}."))),
                )));
            }
        };
        let started = self.backend.start(method, json!({}));
        self.started(id, Reply::Resource(uri.to_owned()), started)
    }

    /// The response to a started call now, or the call kept as pending.
    fn started(&mut self, id: Value, reply: Reply, started: Started) -> Accepted {
        match started {
            Started::Done(answer) => Accepted::Now(Some(respond(id, reply.of(answer)))),
            Started::Pending(ticket) => {
                self.pending.push((ticket, id, reply));
                Accepted::Pending(ticket)
            }
        }
    }

    /// The response to the pending call with `ticket`, now that the backend answered it.
    fn resolve(&mut self, ticket: Ticket, answer: Result<Value, CallError>) -> Option<Value> {
        let at = self.pending.iter().position(|(pending, _, _)| *pending == ticket)?;
        let (_, id, reply) = self.pending.remove(at);
        Some(respond(id, reply.of(answer)))
    }

    /// `notifications/cancelled {requestId}`: drops that request's pending call, unanswered.
    fn cancel(&mut self, params: &Value) {
        let Some(request) = params.get("requestId") else { return };
        let Some(at) = self.pending.iter().position(|(_, id, _)| id == request) else { return };
        let (ticket, _, _) = self.pending.remove(at);
        self.backend.cancel(ticket);
    }
}

impl Reply {
    /// The result a backend's answer makes.
    fn of(&self, answer: Result<Value, CallError>) -> Result<Value, (i64, String)> {
        match self {
            Self::Tool => Ok(tool_result(answer.map_err(|error| error.message))),
            Self::Resource(uri) => {
                let value = answer.map_err(|error| (-32603, error.message))?;
                Ok(json!({
                    "contents": [{ "uri": uri, "mimeType": "application/json", "text": value.to_string() }],
                    "ttlMs": 0,
                    "cacheScope": "private",
                }))
            }
        }
    }
}

/// A tool call's result: the backend's answer, or what went wrong, for the model.
fn tool_result(answer: Result<Value, String>) -> Value {
    match answer {
        Ok(value) => json!({
            "content": [{ "type": "text", "text": value.to_string() }],
            "structuredContent": value,
            "isError": false,
        }),
        Err(message) => json!({
            "content": [{ "type": "text", "text": message }],
            "isError": true,
        }),
    }
}

/// The response to request `id`.
fn respond(id: Value, result: Result<Value, (i64, String)>) -> Value {
    match result {
        Ok(Value::Object(mut result)) => {
            result.insert("resultType".into(), json!("complete"));
            let meta = result.entry("_meta").or_insert_with(|| json!({}));
            if let Value::Object(meta) = meta {
                meta.insert("io.modelcontextprotocol/serverInfo".into(), server_info());
            }
            json!({ "jsonrpc": "2.0", "id": id, "result": result })
        }
        Ok(other) => json!({ "jsonrpc": "2.0", "id": id, "result": other }),
        Err((code, message)) => error(id, code, &message, None),
    }
}

/// A line as JSON, or the error response it gets.
fn read(line: &str) -> Line {
    if line.trim().is_empty() {
        return Line::Empty;
    }
    if line.len() > MAX_LINE {
        return Line::Bad(error(Value::Null, -32600, "The request is too long.", None));
    }
    match serde_json::from_str(line) {
        Ok(message) => Line::Message(message),
        Err(problem) => Line::Bad(error(Value::Null, -32700, &format!("Not JSON: {problem}."), None)),
    }
}

const STATE_URI: &str = "openspindle://state";
const COMMANDS_URI: &str = "openspindle://commands";

fn resources() -> Value {
    json!([
        { "uri": STATE_URI, "name": "state", "title": "OpenSpindle state", "mimeType": "application/json",
          "description": "The project, toolpaths, machine, job, waiting requests and tasks, as `inspect` returns them." },
        { "uri": COMMANDS_URI, "name": "commands", "title": "OpenSpindle commands", "mimeType": "application/json",
          "description": "Every command with its effect and whether it can run now, as `list_commands` returns them." },
    ])
}

fn capabilities() -> Value {
    json!({ "tools": { "listChanged": false }, "resources": {} })
}

fn server_info() -> Value {
    json!({ "name": "openspindle", "title": "OpenSpindle", "version": env!("CARGO_PKG_VERSION") })
}

fn error(id: Value, code: i64, message: &str, data: Option<Value>) -> Value {
    let mut error = json!({ "code": code, "message": message });
    if let (Some(data), Value::Object(error)) = (data, &mut error) {
        error.insert("data".into(), data);
    }
    json!({ "jsonrpc": "2.0", "id": id, "error": error })
}
