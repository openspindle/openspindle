//! The latest status with a monotonic sequence; operations wait on it
//! instead of polling.

use std::cell::RefCell;
use std::future::Future;
use std::rc::Rc;

use openspindle_machine_contract::telemetry::Telemetry;
use tokio::sync::oneshot;

use super::abort::AbortSignal;
use super::errors::{MachineError, MachineResult, connection_lost, timeout};
use super::ports::sleep_ms;

/// Ends a wait early with an error (for example an Alarm during a command).
pub type FailWhen = Box<dyn Fn(&Telemetry) -> Option<MachineError>>;

pub struct StatusWait {
    /// Only statuses newer than this sequence count; None for the current one.
    pub after: Option<u64>,
    pub timeout_ms: f64,
    pub timeout_message: String,
    pub signal: AbortSignal,
    pub fail_when: Option<FailWhen>,
}

impl StatusWait {
    pub fn new(timeout_ms: f64, timeout_message: impl Into<String>, signal: &AbortSignal) -> Self {
        Self {
            after: None,
            timeout_ms,
            timeout_message: timeout_message.into(),
            signal: signal.clone(),
            fail_when: None,
        }
    }

    pub fn after(mut self, sequence: u64) -> Self {
        self.after = Some(sequence);
        self
    }

    pub fn fail_when(mut self, fail_when: impl Fn(&Telemetry) -> Option<MachineError> + 'static) -> Self {
        self.fail_when = Some(Box::new(fail_when));
        self
    }
}

struct Waiter {
    id: u64,
    after: u64,
    predicate: Box<dyn Fn(&Telemetry) -> bool>,
    fail_when: Option<FailWhen>,
    settle: oneshot::Sender<MachineResult<Telemetry>>,
}

#[derive(Default)]
struct State {
    telemetry: Option<Telemetry>,
    sequence: u64,
    waiters: Vec<Waiter>,
    next_id: u64,
}

#[derive(Default)]
pub struct TelemetryStore {
    state: RefCell<State>,
}

impl TelemetryStore {
    pub fn new() -> Rc<Self> {
        Rc::new(Self::default())
    }

    pub fn telemetry(&self) -> Option<Telemetry> {
        self.state.borrow().telemetry.clone()
    }

    pub fn sequence(&self) -> u64 {
        self.state.borrow().sequence
    }

    /// Records a status. The caller runs its observers, then `settle_waiters`, so observers see
    /// the same moment as the waiters.
    pub fn record(&self, telemetry: Telemetry) {
        let mut state = self.state.borrow_mut();
        state.telemetry = Some(telemetry);
        state.sequence += 1;
    }

    /// Settles every waiter the latest status satisfies or fails.
    pub fn settle_waiters(&self) {
        let (telemetry, sequence, waiters) = {
            let mut state = self.state.borrow_mut();
            let Some(telemetry) = state.telemetry.clone() else { return };
            (telemetry, state.sequence, std::mem::take(&mut state.waiters))
        };
        let mut remaining = vec![];
        for waiter in waiters {
            if let Some(waiter) = evaluate(waiter, &telemetry, sequence) {
                remaining.push(waiter);
            }
        }
        // Predicates may have registered new waiters meanwhile.
        let mut state = self.state.borrow_mut();
        remaining.append(&mut state.waiters);
        state.waiters = remaining;
    }

    /// Waits for a status newer than `options.after` that satisfies `predicate`. The waiter is
    /// registered, and a status already newer is tested, before this returns.
    pub fn wait_for<P: Fn(&Telemetry) -> bool + 'static>(
        self: &Rc<Self>,
        predicate: P,
        options: StatusWait,
    ) -> impl Future<Output = MachineResult<Telemetry>> + use<P> {
        let (settle, settled) = oneshot::channel();
        let store = self.clone();
        let signal = options.signal.clone();
        let registered = if signal.aborted() {
            let _ = settle.send(Err(signal.error()));
            None
        } else {
            let (id, after, current) = {
                let mut state = self.state.borrow_mut();
                state.next_id += 1;
                (
                    state.next_id,
                    options.after.unwrap_or(state.sequence),
                    state.telemetry.clone().map(|t| (t, state.sequence)),
                )
            };
            let waiter =
                Waiter { id, after, predicate: Box::new(predicate), fail_when: options.fail_when, settle };
            // A status newer than `after` may already be here.
            let waiter = match current {
                Some((telemetry, sequence)) => evaluate(waiter, &telemetry, sequence),
                None => Some(waiter),
            };
            waiter.map(|waiter| {
                self.state.borrow_mut().waiters.push(waiter);
                id
            })
        };
        let timeout_ms = options.timeout_ms;
        let timeout_message = options.timeout_message;
        async move {
            let Some(id) = registered else {
                return settled
                    .await
                    .unwrap_or_else(|_| Err(connection_lost("The machine is disconnected.")));
            };
            let mut settled = settled;
            let result = tokio::select! {
                result = &mut settled => result.unwrap_or_else(|_| Err(connection_lost("The machine is disconnected."))),
                () = sleep_ms(timeout_ms) => Err(timeout(timeout_message)),
                reason = signal.wait() => Err(reason),
            };
            store.remove(id);
            // A waiter settled just as the timer fired keeps its result.
            match settled.try_recv() {
                Ok(settled) if result.is_err() => settled,
                _ => result,
            }
        }
    }

    fn remove(&self, id: u64) {
        self.state.borrow_mut().waiters.retain(|waiter| waiter.id != id);
    }

    /// Fails every waiter; used when the connection closes.
    pub fn fail(&self, error: &MachineError) {
        let waiters = std::mem::take(&mut self.state.borrow_mut().waiters);
        for waiter in waiters {
            let _ = waiter.settle.send(Err(error.clone()));
        }
    }
}

/// Settles a waiter by `telemetry`, or hands it back to keep waiting.
fn evaluate(waiter: Waiter, telemetry: &Telemetry, sequence: u64) -> Option<Waiter> {
    if sequence <= waiter.after {
        return Some(waiter);
    }
    if let Some(failure) = waiter.fail_when.as_ref().and_then(|fail_when| fail_when(telemetry)) {
        let _ = waiter.settle.send(Err(failure));
        return None;
    }
    if (waiter.predicate)(telemetry) {
        let _ = waiter.settle.send(Ok(telemetry.clone()));
        return None;
    }
    Some(waiter)
}
