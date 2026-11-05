//! Cancelling what an operation waits for, with a reason: the controller's Stop, a lost
//! connection, a caller that withdrew (the TS core's AbortController and AbortSignal). The core
//! runs on one thread, so a signal is shared by `Rc`.

use std::cell::RefCell;
use std::rc::Rc;

use tokio::sync::Notify;

use super::errors::{MachineError, cancelled};

#[derive(Default)]
struct Inner {
    reason: RefCell<Option<MachineError>>,
    notify: Notify,
}

/// Aborts its signal once, with a reason.
#[derive(Clone, Default)]
pub struct AbortController {
    inner: Rc<Inner>,
}

impl AbortController {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn signal(&self) -> AbortSignal {
        AbortSignal { inner: Some(self.inner.clone()) }
    }

    /// Aborts with `reason`; later aborts keep the first reason.
    pub fn abort(&self, reason: MachineError) {
        {
            let mut current = self.inner.reason.borrow_mut();
            if current.is_some() {
                return;
            }
            *current = Some(reason);
        }
        self.inner.notify.notify_waiters();
    }
}

/// Whether, and why, an operation was aborted; `AbortSignal::never()` never is.
#[derive(Clone, Default)]
pub struct AbortSignal {
    inner: Option<Rc<Inner>>,
}

impl AbortSignal {
    pub fn never() -> Self {
        Self { inner: None }
    }

    pub fn aborted(&self) -> bool {
        self.inner.as_ref().is_some_and(|inner| inner.reason.borrow().is_some())
    }

    /// The error an aborted operation surfaces: its reason.
    pub fn error(&self) -> MachineError {
        self.inner.as_ref().and_then(|inner| inner.reason.borrow().clone()).unwrap_or_else(cancelled)
    }

    /// Fails with the reason when aborted.
    pub fn check(&self) -> Result<(), MachineError> {
        if self.aborted() { Err(self.error()) } else { Ok(()) }
    }

    /// Resolves with the reason once aborted; never for a signal that cannot be.
    pub async fn wait(&self) -> MachineError {
        let Some(inner) = &self.inner else { return std::future::pending().await };
        loop {
            let notified = inner.notify.notified();
            if let Some(reason) = inner.reason.borrow().clone() {
                return reason;
            }
            notified.await;
        }
    }

    /// Aborted when either is, with the first one's reason.
    pub fn any(&self, other: &AbortSignal) -> AbortSignal {
        if self.inner.is_none() {
            return other.clone();
        }
        if other.inner.is_none() {
            return self.clone();
        }
        let controller = AbortController::new();
        for signal in [self, other] {
            if signal.aborted() {
                controller.abort(signal.error());
                return controller.signal();
            }
        }
        let signal = controller.signal();
        let (first, second) = (self.clone(), other.clone());
        tokio::task::spawn_local(async move {
            let reason = tokio::select! {
                reason = first.wait() => reason,
                reason = second.wait() => reason,
            };
            controller.abort(reason);
        });
        signal
    }
}
