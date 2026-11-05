//! The only owner of the machine connection. Every request passes the same
//! admission chain that produces snapshot availability; operations run one at a time, reads
//! during a program are deferred, and Stop preempts everything.
//!
//! The controller runs on one thread (`handle::MachineHandle` starts it), so its state is in a
//! `RefCell`, borrowed briefly and never while it calls out to the session, an operation or the
//! adapter, which may call back into it.
//!
//! By responsibility: `connection` (connect, disconnect, reset), `commands` (commands, the
//! console, Stop), `job` (preparing, running and following a program), `reads` (reads, shared and
//! deferred), `auto_reads` (what the controller reads on its own), `settings` (anchors and the
//! configuration file), `operations` (admission and the one operation at a time), `snapshot`
//! (what it publishes) and `events` (what the session reports).

mod auto_reads;
mod commands;
mod connection;
mod events;
mod job;
mod operations;
mod reads;
mod settings;
mod snapshot;

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::{Rc, Weak};
use std::sync::Arc;

use openspindle_machine_contract::anchors::AnchorConfiguration;
use openspindle_machine_contract::commands::ProbeContact;
use openspindle_machine_contract::height_map::HeightMap;
use openspindle_machine_contract::snapshot::{
    Activity, AnchorsState, ConnectTarget, DeferredOperation, MachineSnapshot, ToolSetterReading,
};
use tokio::sync::watch;

use crate::firmware::adapter::FirmwareAdapter;

use super::abort::AbortController;
use super::discovery::DiscoveryService;
use super::errors::MachineError;
use super::job_execution::JobExecution;
use super::operations::configuration::TransferCancel;
use super::ports::Clock;
use super::session::MachineSession;
use super::trace::ProtocolTrace;
use auto_reads::AutoReads;
use job::Prepared;
use reads::SharedRead;

/// The operation in progress, and what aborts it.
struct Foreground {
    id: u64,
    activity: Activity,
    controller: AbortController,
}

/// The connection, with what the controller keeps about it.
struct Link {
    id: u64,
    session: Rc<MachineSession>,
    /// Changes on every connection, even to the same network address.
    connection_id: String,
    /// Settings were saved over it that the machine applies once it restarts.
    restart_needed: bool,
}

/// The machine a dropped job plays on, and what ends connecting to it.
struct Rejoin {
    target: ConnectTarget,
    cancelled: Rc<Cell<bool>>,
}

struct State {
    link: Option<Link>,
    next_link: u64,
    last_error: Option<String>,
    activity: Option<Foreground>,
    next_activity: u64,
    deferred: Vec<DeferredOperation>,
    anchor_read: SharedRead<AnchorConfiguration>,
    height_map_read: SharedRead<HeightMap>,
    next_caller: u64,
    /// The job run last, until another replaces it or it is dismissed.
    job: Option<JobExecution>,
    /// The programs prepared last or being prepared, newest first, found by their source.
    prepared: Vec<(Arc<str>, Prepared)>,
    /// Disconnect counts up: a connect still looking up the device's name then gives up.
    disconnects: u64,
    /// The transfer in flight, which Stop cancels.
    transfer: Option<TransferCancel>,
    lockout: Option<String>,
    /// A reset is waiting for the machine to come back; connecting or disconnecting ends it.
    restart: Option<Rc<Cell<bool>>>,
    /// The connection dropped under a job: the controller connects to its machine again until
    /// that succeeds or the user gives up.
    rejoin: Option<Rejoin>,
    anchors: AnchorsState,
    /// What the controller read on its own on this connection.
    auto_reads: AutoReads,
    /// What the tool setter measured for the tool in the spindle, as last read.
    tool_setter: Option<ToolSetterReading>,
    /// The contacts the machine reported while a probe touch runs (`probe_touch`); None while
    /// none does.
    probe_contacts: Option<Vec<ProbeContact>>,
    used_run_ids: VecDeque<String>,
    current: Arc<MachineSnapshot>,
    dirty: bool,
    notify_queued: bool,
}

pub struct MachineController {
    me: Weak<Self>,
    adapter: &'static dyn FirmwareAdapter,
    clock: Clock,
    trace: ProtocolTrace,
    discovery: DiscoveryService,
    snapshots: watch::Sender<Arc<MachineSnapshot>>,
    state: RefCell<State>,
}

fn message(error: &MachineError) -> String {
    error.message.clone()
}

impl MachineController {
    /// `error`: why there is no connection as this controller starts, which its snapshots report
    /// until the next connect.
    pub fn new(
        adapter: &'static dyn FirmwareAdapter,
        clock: Clock,
        trace: ProtocolTrace,
        snapshots: watch::Sender<Arc<MachineSnapshot>>,
        error: Option<String>,
    ) -> Rc<Self> {
        let current = Arc::new(MachineSnapshot::disconnected(0, None, None));
        Rc::new_cyclic(|me| Self {
            me: me.clone(),
            adapter,
            clock: clock.clone(),
            trace,
            discovery: DiscoveryService::new(adapter),
            snapshots,
            state: RefCell::new(State {
                link: None,
                next_link: 0,
                last_error: error,
                activity: None,
                next_activity: 0,
                deferred: vec![],
                anchor_read: SharedRead::default(),
                height_map_read: SharedRead::default(),
                next_caller: 0,
                job: None,
                prepared: vec![],
                disconnects: 0,
                transfer: None,
                lockout: None,
                restart: None,
                rejoin: None,
                anchors: AnchorsState { value: None, reading: false, error: None },
                auto_reads: AutoReads::default(),
                tool_setter: None,
                probe_contacts: None,
                used_run_ids: VecDeque::new(),
                current,
                dirty: true,
                notify_queued: false,
            }),
        })
    }

    fn rc(&self) -> Option<Rc<Self>> {
        self.me.upgrade()
    }

    fn now(&self) -> f64 {
        (self.clock)()
    }

    /// The current connection's session, ready or not.
    fn session(&self) -> Option<Rc<MachineSession>> {
        self.state.borrow().link.as_ref().map(|link| link.session.clone())
    }

    /// The current connection's session once the device is verified.
    fn ready_session(&self) -> Option<Rc<MachineSession>> {
        self.session().filter(|session| session.ready())
    }

    fn is_current(&self, link: u64) -> bool {
        self.state.borrow().link.as_ref().is_some_and(|current| current.id == link)
    }

    /// The recent protocol exchange, across connections, for Help › Export Protocol Trace.
    pub fn trace(&self) -> &ProtocolTrace {
        &self.trace
    }

    pub fn dispose(&self) {
        self.end_rejoin();
        if let Some(session) = self.session() {
            session.close(None);
        }
        self.discovery.dispose();
    }
}
