//! What the core needs from its host: the time, and where it logs what it cannot
//! tell the user (the `log` crate). Sockets and timers are tokio's; the core runs on a
//! current-thread runtime with a `LocalSet` (see `controller::MachineHandle`).

use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Milliseconds since the epoch.
pub type Clock = Arc<dyn Fn() -> f64 + Send + Sync>;

pub fn system_clock() -> Clock {
    Arc::new(|| {
        SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |elapsed| elapsed.as_secs_f64() * 1000.0)
    })
}

/// Sleeps `milliseconds` of the runtime's time.
pub async fn sleep_ms(milliseconds: f64) {
    tokio::time::sleep(duration_ms(milliseconds)).await;
}

pub fn duration_ms(milliseconds: f64) -> Duration {
    Duration::from_secs_f64(milliseconds.max(0.0) / 1000.0)
}
