//! Reads the machine answers with a value: run now, or deferred while a program runs, and shared
//! by every caller asking while one of its kind waits or runs.

use std::future::Future;
use std::rc::Rc;

use futures::FutureExt;
use futures::future::LocalBoxFuture;
use openspindle_machine_contract::anchors::AnchorConfiguration;
use openspindle_machine_contract::command_rules::{Admission, AdmissionRequest, Operation};
use openspindle_machine_contract::height_map::HeightMap;
use openspindle_machine_contract::snapshot::{
    ActivityKind, AnchorsState, ConnectedDevice, DeferredKind, DeferredOperation,
};
use openspindle_machine_contract::switches::SwitchReport;
use tokio::sync::oneshot;

use crate::core::abort::AbortSignal;
use crate::core::admission::admit;
use crate::core::errors::{MachineError, MachineErrorCode, MachineResult, cancelled, refused};
use crate::core::operations::context::OperationContext;
use crate::core::operations::reads::{read_anchor_configuration, read_height_map, read_switches};

use super::{MachineController, State, message};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ReadKind {
    Anchors,
    HeightMap,
}

impl ReadKind {
    fn deferred(self) -> DeferredKind {
        match self {
            Self::Anchors => DeferredKind::ReadAnchors,
            Self::HeightMap => DeferredKind::ReadHeightMap,
        }
    }

    fn operation(self) -> Operation {
        match self {
            Self::Anchors => Operation::ReadAnchors,
            Self::HeightMap => Operation::ReadHeightMap,
        }
    }

    pub(super) fn of(kind: DeferredKind) -> Self {
        match kind {
            DeferredKind::ReadAnchors => Self::Anchors,
            DeferredKind::ReadHeightMap => Self::HeightMap,
        }
    }
}

type Caller<T> = (u64, oneshot::Sender<MachineResult<T>>);

/// A kind's read, deferred or running, which every caller asking meanwhile shares.
pub(super) struct SharedRead<T> {
    /// Its entry's id in the deferred list while it waits for the machine.
    deferred: Option<String>,
    running: bool,
    callers: Vec<Caller<T>>,
}

impl<T> Default for SharedRead<T> {
    fn default() -> Self {
        Self { deferred: None, running: false, callers: vec![] }
    }
}

/// A read's results, by kind.
trait ReadResult: Clone + 'static {
    const KIND: ReadKind;
    fn read(state: &mut State) -> &mut SharedRead<Self>;
}

impl ReadResult for AnchorConfiguration {
    const KIND: ReadKind = ReadKind::Anchors;
    fn read(state: &mut State) -> &mut SharedRead<Self> {
        &mut state.anchor_read
    }
}

impl ReadResult for HeightMap {
    const KIND: ReadKind = ReadKind::HeightMap;
    fn read(state: &mut State) -> &mut SharedRead<Self> {
        &mut state.height_map_read
    }
}

impl MachineController {
    pub fn read_anchors(
        self: &Rc<Self>,
        signal: Option<AbortSignal>,
    ) -> impl Future<Output = MachineResult<AnchorConfiguration>> + use<> {
        self.read::<AnchorConfiguration>(signal)
    }

    pub fn read_height_map(
        self: &Rc<Self>,
        signal: Option<AbortSignal>,
    ) -> impl Future<Output = MachineResult<HeightMap>> + use<> {
        self.read::<HeightMap>(signal)
    }

    /// Reads the machine's switches, as diagnosis inspects them: in the states the firmware
    /// takes it in, an alarm among them, never while a program runs.
    pub async fn read_switches(self: &Rc<Self>) -> MachineResult<SwitchReport> {
        self.admit_now(AdmissionRequest::Operation(Operation::ReadSwitches))?;
        self.operate(ActivityKind::Inspection, "Reading switches", |context| async move {
            read_switches(&context).await
        })
        .await
    }

    /// Runs a read now, or defers it while a program runs. A caller asking while a read of its
    /// kind is deferred or running joins it, so one read answers everyone waiting.
    fn read<T: ReadResult>(
        self: &Rc<Self>,
        signal: Option<AbortSignal>,
    ) -> impl Future<Output = MachineResult<T>> + use<T> {
        let joined = self.join_or_start::<T>(signal.as_ref());
        async move { joined?.await }
    }

    fn join_or_start<T: ReadResult>(
        self: &Rc<Self>,
        signal: Option<&AbortSignal>,
    ) -> MachineResult<LocalBoxFuture<'static, MachineResult<T>>> {
        if signal.is_some_and(AbortSignal::aborted) {
            return Err(cancelled());
        }
        let running = T::read(&mut self.state.borrow_mut()).running;
        // Joining a read that runs sends nothing, so it needs no admission.
        if !running {
            let verdict = self.admit_now(AdmissionRequest::Operation(T::KIND.operation()))?;
            if verdict == Admission::Allow {
                self.run_read(T::KIND);
            } else if T::read(&mut self.state.borrow_mut()).deferred.is_none() {
                let id = uuid::Uuid::new_v4().to_string();
                let entry =
                    DeferredOperation { id: id.clone(), kind: T::KIND.deferred(), requested_at: self.now() };
                {
                    let mut state = self.state.borrow_mut();
                    T::read(&mut state).deferred = Some(id);
                    state.deferred.push(entry);
                }
                self.publish();
            }
        }
        Ok(self.join_read::<T>(signal.cloned()))
    }

    /// Runs a kind's read now, taking it out of the deferred list if it waited there.
    fn run_read(self: &Rc<Self>, kind: ReadKind) {
        match kind {
            ReadKind::Anchors => {
                let controller = self.clone();
                self.run_read_of::<AnchorConfiguration, _, _>(
                    ActivityKind::Anchors,
                    "Reading anchors",
                    move |context| async move {
                        {
                            let mut state = controller.state.borrow_mut();
                            state.anchors.reading = true;
                            state.anchors.error = None;
                        }
                        controller.publish();
                        let read = read_anchor_configuration(&context).await;
                        controller.state.borrow_mut().anchors = match &read {
                            Ok(value) => {
                                AnchorsState { value: Some(value.clone()), reading: false, error: None }
                            }
                            Err(error) => {
                                AnchorsState { value: None, reading: false, error: Some(message(error)) }
                            }
                        };
                        read
                    },
                );
            }
            ReadKind::HeightMap => {
                self.run_read_of::<HeightMap, _, _>(
                    ActivityKind::HeightMap,
                    "Reading the height map",
                    |context| async move {
                        let machine = context
                            .session
                            .device()
                            .map(|device: ConnectedDevice| device.machine_id())
                            .unwrap_or_default();
                        read_height_map(&context, &machine).await
                    },
                );
            }
        }
    }

    fn run_read_of<T: ReadResult, F, Fut>(self: &Rc<Self>, kind: ActivityKind, label: &'static str, work: F)
    where
        F: FnOnce(OperationContext) -> Fut + 'static,
        Fut: Future<Output = MachineResult<T>> + 'static,
    {
        {
            let mut state = self.state.borrow_mut();
            let waited = T::read(&mut state).deferred.take();
            if let Some(waited) = waited {
                state.deferred.retain(|entry| entry.id != waited);
            }
            T::read(&mut state).running = true;
        }
        // The machine is taken now: a snapshot between this and the work shows the read.
        let begun = self.begin_operation(kind, label);
        let controller = self.clone();
        tokio::task::spawn_local(async move {
            let result = match begun {
                Ok((id, context)) => {
                    let result = work(context).await;
                    controller.end(id);
                    result
                }
                Err(error) => Err(error),
            };
            for (_, caller) in controller.end_read::<T>() {
                let _ = caller.send(result.clone());
            }
        });
    }

    /// Waits on a kind's read. The signal withdraws only this caller; a deferred read that every
    /// caller left leaves the deferred list.
    fn join_read<T: ReadResult>(
        self: &Rc<Self>,
        signal: Option<AbortSignal>,
    ) -> LocalBoxFuture<'static, MachineResult<T>> {
        let (settle, settled) = oneshot::channel();
        let id = {
            let mut state = self.state.borrow_mut();
            state.next_caller += 1;
            let id = state.next_caller;
            T::read(&mut state).callers.push((id, settle));
            id
        };
        let controller = self.me.clone();
        let signal = signal.unwrap_or_else(AbortSignal::never);
        async move {
            let mut settled = settled;
            tokio::select! {
                result = &mut settled => result.unwrap_or_else(|_| Err(cancelled())),
                _ = signal.wait() => {
                    let Some(controller) = controller.upgrade() else { return Err(cancelled()) };
                    let waiting = {
                        let mut state = controller.state.borrow_mut();
                        let read = T::read(&mut state);
                        read.callers.retain(|(caller, _)| *caller != id);
                        read.deferred.clone().map(|deferred| (deferred, read.callers.is_empty()))
                    };
                    let Some((deferred, abandoned)) = waiting else { return Err(cancelled()) };
                    if abandoned {
                        controller.state.borrow_mut().deferred.retain(|entry| entry.id != deferred);
                        controller.end_read::<T>();
                        controller.publish();
                    }
                    Err(MachineError::new(MachineErrorCode::Cancelled, "The deferred read was cancelled."))
                }
            }
        }
        .boxed_local()
    }

    /// Ends a kind's read and hands back the callers still waiting on it.
    fn end_read<T: ReadResult>(&self) -> Vec<Caller<T>> {
        let mut state = self.state.borrow_mut();
        let read = T::read(&mut state);
        read.deferred = None;
        read.running = false;
        std::mem::take(&mut read.callers)
    }

    pub(super) fn reject_read(&self, kind: ReadKind, error: MachineError) {
        match kind {
            ReadKind::Anchors => {
                for (_, caller) in self.end_read::<AnchorConfiguration>() {
                    let _ = caller.send(Err(error.clone()));
                }
            }
            ReadKind::HeightMap => {
                for (_, caller) in self.end_read::<HeightMap>() {
                    let _ = caller.send(Err(error.clone()));
                }
            }
        }
    }

    /// Starts the oldest deferred read once the machine admits it.
    pub(super) fn schedule_deferred(&self) {
        loop {
            let next = {
                let state = self.state.borrow();
                if state.activity.is_some() {
                    return;
                }
                state.deferred.first().cloned()
            };
            let Some(next) = next else { return };
            if self.ready_session().is_none() {
                return;
            }
            let kind = ReadKind::of(next.kind);
            let admission = self.with_admission(None, |context| {
                admit(AdmissionRequest::Operation(kind.operation()), context)
            });
            if matches!(admission, Admission::Defer(_)) {
                return;
            }
            self.state.borrow_mut().deferred.retain(|entry| entry.id != next.id);
            self.publish();
            match admission {
                Admission::Refuse(reason) => self.reject_read(kind, refused(reason)),
                _ => {
                    if let Some(controller) = self.rc() {
                        controller.run_read(kind);
                    }
                    return;
                }
            }
        }
    }
}
