use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, Weak};

use serde::Serialize;
use serde_json::{Map, Value, json};
use tokio_util::sync::{CancellationToken, WaitForCancellationFuture};

use crate::{ErrorCode, Frame, Params, Reply, RpcError};

type BoxFuture<T> = Pin<Box<dyn Future<Output = T> + Send>>;
type MethodHandler = Arc<dyn Fn(Params, CallContext) -> BoxFuture<Result<Reply, RpcError>> + Send + Sync>;
type EventHandler = Arc<dyn Fn(Params, Emitter, CallContext) -> Result<Unsubscribe, RpcError> + Send + Sync>;

/// Served calls in flight per budget; more fail with BUSY.
const MAX_IN_FLIGHT: usize = 64;

/// The in-flight budget a method's calls count against (a contract method's `budget`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Budget {
    /// Shared by every method that names no budget.
    Default,
    /// Shared by the methods naming it, so a full budget refuses only its own methods.
    Named(&'static str),
    /// Never refused.
    Unlimited,
}

/// Aborted when the caller cancels or the connection closes. Handlers that can stop early
/// watch it; a result that comes after is dropped.
#[derive(Debug, Clone, Default)]
pub struct CallContext {
    token: CancellationToken,
}

impl CallContext {
    pub fn is_cancelled(&self) -> bool {
        self.token.is_cancelled()
    }

    pub fn cancelled(&self) -> WaitForCancellationFuture<'_> {
        self.token.cancelled()
    }

    pub fn token(&self) -> CancellationToken {
        self.token.clone()
    }
}

/// What ends a subscription a handler started: called once, when the caller cancels or the
/// connection closes.
pub struct Unsubscribe(Option<Box<dyn FnOnce() + Send>>);

impl Unsubscribe {
    pub fn new(run: impl FnOnce() + Send + 'static) -> Self {
        Self(Some(Box::new(run)))
    }

    /// For a subscription that holds nothing to release.
    pub fn none() -> Self {
        Self(None)
    }

    fn run(mut self) {
        if let Some(run) = self.0.take() {
            run();
        }
    }
}

/// Sends a subscription's events while the subscription lasts; afterwards it drops them.
#[derive(Clone)]
pub struct Emitter {
    connection: Weak<Connection>,
    id: u64,
    serial: u64,
}

impl Emitter {
    /// Whether the event went out: false once the subscription ended.
    pub fn emit(&self, data: impl Serialize) -> bool {
        let Some(connection) = self.connection.upgrade() else { return false };
        let Ok(data) = serde_json::to_value(data) else {
            log::error!("An event of subscription {} could not be written", self.id);
            return false;
        };
        {
            let state = connection.state();
            if state.closed
                || state.subscriptions.get(&self.id).map(|entry| entry.serial) != Some(self.serial)
            {
                return false;
            }
        }
        connection.send(message(self.id, "event", Some(("data", data))));
        true
    }

    /// Whether the subscription still lasts.
    pub fn active(&self) -> bool {
        self.connection.upgrade().is_some_and(|connection| {
            let state = connection.state();
            !state.closed && state.subscriptions.get(&self.id).map(|entry| entry.serial) == Some(self.serial)
        })
    }
}

/// One side's served surface: methods by name, with their budgets, and events by name.
#[derive(Default)]
pub struct Service {
    methods: HashMap<&'static str, (Budget, MethodHandler)>,
    events: HashMap<&'static str, EventHandler>,
}

impl Service {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn method<F, Fut>(self, name: &'static str, handler: F) -> Self
    where
        F: Fn(Params, CallContext) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<Reply, RpcError>> + Send + 'static,
    {
        self.method_in(name, Budget::Default, handler)
    }

    pub fn method_in<F, Fut>(mut self, name: &'static str, budget: Budget, handler: F) -> Self
    where
        F: Fn(Params, CallContext) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<Reply, RpcError>> + Send + 'static,
    {
        let handler: MethodHandler = Arc::new(move |params, context| Box::pin(handler(params, context)));
        self.methods.insert(name, (budget, handler));
        self
    }

    pub fn event<F>(mut self, name: &'static str, handler: F) -> Self
    where
        F: Fn(Params, Emitter, CallContext) -> Result<Unsubscribe, RpcError> + Send + Sync + 'static,
    {
        self.events.insert(name, Arc::new(handler));
        self
    }

    pub fn method_names(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.methods.keys().copied()
    }

    pub fn event_names(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.events.keys().copied()
    }
}

struct ServedCall {
    token: CancellationToken,
    budget: Budget,
    serial: u64,
}

struct ServedSubscription {
    token: CancellationToken,
    unsubscribe: Unsubscribe,
    serial: u64,
}

#[derive(Default)]
struct State {
    closed: bool,
    next_serial: u64,
    calls: HashMap<u64, ServedCall>,
    subscriptions: HashMap<u64, ServedSubscription>,
}

impl State {
    /// An id names one served call or subscription until it ends; it cannot name another.
    fn in_use(&self, id: u64) -> bool {
        self.calls.contains_key(&id) || self.subscriptions.contains_key(&id)
    }

    fn serial(&mut self) -> u64 {
        self.next_serial += 1;
        self.next_serial
    }

    fn calls_in(&self, budget: Budget) -> usize {
        self.calls.values().filter(|call| call.budget == budget).count()
    }
}

/// One peer's connection to a service: it takes the peer's frames and sends the replies
/// through `send`. Calls run on the tokio runtime it is used from.
pub struct Connection {
    service: Arc<Service>,
    outgoing: Box<dyn Fn(Frame) + Send + Sync>,
    state: Mutex<State>,
}

fn message(id: u64, kind: &str, field: Option<(&str, Value)>) -> Frame {
    let mut object = Map::new();
    object.insert("rpc".into(), json!(1));
    object.insert("kind".into(), json!(kind));
    object.insert("id".into(), json!(id));
    if let Some((name, value)) = field {
        object.insert(name.into(), value);
    }
    Frame::new(Value::Object(object))
}

fn error_value(error: &RpcError) -> Value {
    serde_json::to_value(error)
        .unwrap_or_else(|_| json!({ "code": "INTERNAL", "message": "The request failed." }))
}

fn reused(id: u64) -> RpcError {
    RpcError::busy(format!("Request {id} is still in flight."))
}

/// A message's kind, id and the field it carries, after the checks of `isRpcMessage`.
struct Incoming {
    kind: String,
    id: u64,
    name: Option<String>,
    params: Value,
}

/// The largest id the page's `Number.isSafeInteger` accepts.
const MAX_SAFE_INTEGER: u64 = (1 << 53) - 1;

fn incoming(message: Value) -> Option<Incoming> {
    let Value::Object(mut object) = message else { return None };
    if object.get("rpc") != Some(&json!(1)) {
        return None;
    }
    let id = object.get("id")?.as_u64().filter(|id| *id <= MAX_SAFE_INTEGER)?;
    let kind = object.get("kind")?.as_str()?.to_owned();
    let name = match kind.as_str() {
        "call" => Some(object.get("method")?.as_str()?.to_owned()),
        "subscribe" => Some(object.get("event")?.as_str()?.to_owned()),
        _ => None,
    };
    let params = object.remove("params").unwrap_or(Value::Null);
    Some(Incoming { kind, id, name, params })
}

impl Connection {
    pub fn new(service: Arc<Service>, send: impl Fn(Frame) + Send + Sync + 'static) -> Arc<Self> {
        Arc::new(Self { service, outgoing: Box::new(send), state: Mutex::new(State::default()) })
    }

    fn state(&self) -> MutexGuard<'_, State> {
        // A handler that panicked while holding the lock leaves nothing half-written: the state
        // is maps of what is in flight.
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn send(&self, frame: Frame) {
        if !self.state().closed {
            (self.outgoing)(frame);
        }
    }

    fn send_error(&self, id: u64, error: &RpcError) {
        self.send(message(id, "error", Some(("error", error_value(error)))));
    }

    fn send_end(&self, id: u64, error: Option<&RpcError>) {
        self.send(message(id, "end", error.map(|error| ("error", error_value(error)))));
    }

    pub fn is_closed(&self) -> bool {
        self.state().closed
    }

    /// Takes one frame from the peer. Anything that is not an RPC message is ignored, as the
    /// page's endpoint ignores it; so are results, errors and events: this side calls nothing.
    pub fn receive(self: &Arc<Self>, frame: Frame) {
        let Frame { message, blobs } = frame;
        let Some(Incoming { kind, id, name, params }) = incoming(message) else { return };
        let params = Params::new(params, blobs);
        match (kind.as_str(), name) {
            ("call", Some(method)) => self.serve_call(id, &method, params),
            ("subscribe", Some(event)) => self.serve_subscription(id, &event, params),
            ("cancel", _) => self.cancel(id),
            _ => {}
        }
    }

    fn serve_call(self: &Arc<Self>, id: u64, method: &str, params: Params) {
        let (handler, context, serial) = {
            let mut state = self.state();
            if state.closed {
                return;
            }
            if state.in_use(id) {
                drop(state);
                return self.send_error(id, &reused(id));
            }
            let Some((budget, handler)) = self.service.methods.get(method) else {
                drop(state);
                return self.send_error(
                    id,
                    &RpcError::new(ErrorCode::NotFound, format!("Unknown method {method}.")),
                );
            };
            if *budget != Budget::Unlimited && state.calls_in(*budget) >= MAX_IN_FLIGHT {
                drop(state);
                return self.send_error(id, &RpcError::busy("Too many requests in flight."));
            }
            let token = CancellationToken::new();
            let serial = state.serial();
            state.calls.insert(id, ServedCall { token: token.clone(), budget: *budget, serial });
            (handler.clone(), CallContext { token }, serial)
        };
        log::debug!("Serving {method} ({id})");
        let connection = Arc::clone(self);
        let method = method.to_owned();
        tokio::spawn(async move {
            let outcome = handler(params, context).await;
            {
                let mut state = connection.state();
                if state.calls.get(&id).map(|call| call.serial) != Some(serial) {
                    return;
                }
                state.calls.remove(&id);
            }
            match outcome {
                Ok(reply) => {
                    let Reply { value, blobs } = reply;
                    let mut frame = message(id, "result", value.map(|value| ("result", value)));
                    frame.blobs = blobs;
                    connection.send(frame);
                }
                Err(error) => {
                    if error.code == ErrorCode::Internal {
                        log::error!("Serving {method} failed: {}", error.message);
                    }
                    connection.send_error(id, &error);
                }
            }
        });
    }

    fn serve_subscription(self: &Arc<Self>, id: u64, event: &str, params: Params) {
        let (handler, context, serial) = {
            let mut state = self.state();
            if state.closed {
                return;
            }
            if state.in_use(id) {
                drop(state);
                return self.send_end(id, Some(&reused(id)));
            }
            let Some(handler) = self.service.events.get(event) else {
                drop(state);
                return self.send_end(
                    id,
                    Some(&RpcError::new(ErrorCode::NotFound, format!("Unknown event {event}."))),
                );
            };
            let token = CancellationToken::new();
            let serial = state.serial();
            // Registered before the handler runs, so an immediate replay is delivered.
            state.subscriptions.insert(
                id,
                ServedSubscription { token: token.clone(), unsubscribe: Unsubscribe::none(), serial },
            );
            (handler.clone(), CallContext { token }, serial)
        };
        log::debug!("Subscribing to {event} ({id})");
        let emitter = Emitter { connection: Arc::downgrade(self), id, serial };
        match handler(params, emitter, context) {
            Ok(unsubscribe) => {
                let mut state = self.state();
                match state.subscriptions.get_mut(&id) {
                    Some(entry) if entry.serial == serial => entry.unsubscribe = unsubscribe,
                    // Cancelled, or the connection closed, while the handler ran.
                    _ => {
                        drop(state);
                        unsubscribe.run();
                    }
                }
            }
            Err(error) => {
                let mut state = self.state();
                if state.subscriptions.get(&id).map(|entry| entry.serial) == Some(serial) {
                    state.subscriptions.remove(&id);
                }
                drop(state);
                self.send_end(id, Some(&error));
            }
        }
    }

    fn cancel(&self, id: u64) {
        let subscription = {
            let mut state = self.state();
            if let Some(call) = state.calls.remove(&id) {
                call.token.cancel();
            }
            state.subscriptions.remove(&id)
        };
        if let Some(subscription) = subscription {
            subscription.token.cancel();
            subscription.unsubscribe.run();
        }
    }

    /// Ends every call and subscription; nothing more goes out.
    pub fn close(&self) {
        let subscriptions = {
            let mut state = self.state();
            if state.closed {
                return;
            }
            state.closed = true;
            for (_, call) in state.calls.drain() {
                call.token.cancel();
            }
            state.subscriptions.drain().map(|(_, subscription)| subscription).collect::<Vec<_>>()
        };
        for subscription in subscriptions {
            subscription.token.cancel();
            subscription.unsubscribe.run();
        }
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.close();
    }
}
