//! The work light's inactivity timer: the idle period it is timing, and whether it has turned the
//! light off in it.

use std::time::{Instant, SystemTime};

use openspindle_ports::ConnectionStatus;

/// What an idle period belongs to: the connection (its id, status and whether it restarts) and
/// the minutes set. A change starts a new period.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct IdleTarget {
    pub connection: Option<String>,
    pub status: ConnectionStatus,
    pub restarting: bool,
    pub minutes: u32,
}

/// The idle period the inactivity timer is timing.
#[derive(Clone, Debug, Default)]
pub struct WorkLightIdle {
    pub(crate) target: Option<IdleTarget>,
    /// Since when the machine has been idle with its light on, without a gap in observing it.
    pub(crate) since: Option<Instant>,
    /// When it was last checked, on the monotonic and the wall clock, and the telemetry then.
    pub(crate) checked_at: Option<Instant>,
    pub(crate) wall_at: Option<SystemTime>,
    pub(crate) telemetry_at: Option<f64>,
    /// The light was sent off in this period: never again until a new one starts.
    pub(crate) attempted: bool,
    /// When the UI is woken next to check again.
    pub(crate) wake_at: Option<Instant>,
}

impl WorkLightIdle {
    /// Notes what the period belongs to now: true when that changed.
    pub(crate) fn retarget(
        &mut self,
        connection: Option<String>,
        status: ConnectionStatus,
        restarting: bool,
        minutes: u32,
    ) -> bool {
        let target = IdleTarget { connection, status, restarting, minutes };
        let changed = self.target.as_ref() != Some(&target);
        self.target = Some(target);
        changed
    }
}
