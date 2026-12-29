//! The accessories: the work light's inactivity timer, which only ever turns
//! the light off (`LightOffWhenIdle`) and never moves the machine.

// The core's own types and imports (`Core`, `Event`, the ports and the state).
use super::*;

use openspindle_ports::{ConnectionStatus, MachineCommand, MachineReason, MachineState, TELEMETRY_FRESH_MS};

/// The longest a check waits before the next one while the timer runs or waits.
const CHECK_EVERY: Duration = Duration::from_secs(1);
/// The most the monotonic and the wall clock may disagree between two checks.
const CLOCK_DRIFT: Duration = Duration::from_secs(1);
/// What the idle-off task is called.
const IDLE_OFF: &str = "Work light off (idle)";

impl Core {
    /// The work light's inactivity timer: kept in the preferences.
    pub(super) fn work_light(&mut self, prefs: WorkLightPrefs) {
        if prefs.inactivity_minutes > 1440 {
            return self.refuse_with(MachineReason::WholeMinutes);
        }
        // The stored preferences would replace a change made before they are read.
        if !self.state.prefs_loaded {
            return self.refuse_with(MachineReason::PreferencesReading);
        }
        if self.state.prefs.prefs.work_light != prefs {
            self.state.prefs.prefs.work_light = prefs;
            self.schedule_prefs_save();
        }
    }

    /// The inactivity timer: once the connected machine has been
    /// idle with its light on and the spindle stopped for the minutes set, observed without a
    /// gap, it turns the light off, once per idle period and never again after a failure. True
    /// when it sent the command.
    pub(super) fn work_light_tick(&mut self, now: Instant) -> bool {
        let wall = SystemTime::now();
        let wall_ms = unix_ms() as f64;
        let minutes = self.state.prefs.prefs.work_light.inactivity_minutes;
        let snapshot = self.state.machine.snapshot.clone();
        let connection = &snapshot.connection;
        let telemetry = snapshot.telemetry.as_ref().filter(|t| t.is_fresh(wall_ms));
        let active = snapshot.job.as_ref().is_some_and(|job| job.is_active())
            || telemetry.is_some_and(|t| {
                t.state != MachineState::Idle
                    || t.job.is_some()
                    || t.spindle_on == Some(true)
                    || t.spindle_rpm.is_some_and(|rpm| rpm > 0.0)
            });
        let light_off = telemetry.is_some_and(|t| t.light_on == Some(false));

        let idle = &mut self.state.device.work_light;
        if idle.wake_at.is_some_and(|at| at <= now) {
            idle.wake_at = None;
        }
        let new_target =
            idle.retarget(connection.id.clone(), connection.status, connection.restarting, minutes);
        if new_target || active || light_off {
            idle.since = None;
            // A new period: the light may be turned off once in it.
            idle.attempted = false;
        }

        // A sleeping app or a gap in the machine's status cannot show it was idle all along.
        let elapsed = idle.checked_at.map(|at| now.saturating_duration_since(at));
        let wall_elapsed = idle.wall_at.map(|at| wall.duration_since(at));
        let fresh_ms = Duration::from_millis(TELEMETRY_FRESH_MS as u64);
        let gap = match (elapsed, wall_elapsed) {
            (Some(elapsed), Some(Ok(wall_elapsed))) => {
                elapsed > fresh_ms || wall_elapsed > fresh_ms || elapsed.abs_diff(wall_elapsed) > CLOCK_DRIFT
            }
            // The wall clock went back.
            (Some(_), Some(Err(_))) => true,
            _ => false,
        };
        let telemetry_gap = match (snapshot.telemetry.as_ref(), idle.telemetry_at) {
            (Some(t), Some(before)) => t.received_at - before > TELEMETRY_FRESH_MS,
            _ => false,
        };
        if gap || telemetry_gap {
            idle.since = None;
        }
        idle.checked_at = Some(now);
        idle.wall_at = Some(wall);
        idle.telemetry_at = snapshot.telemetry.as_ref().map(|t| t.received_at);

        let Some(connection_id) = connection.id.clone().filter(|_| {
            minutes > 0 && connection.status == ConnectionStatus::Connected && !connection.restarting
        }) else {
            idle.since = None;
            return false;
        };
        let Some(telemetry) = telemetry else {
            idle.since = None;
            self.wake_work_light(now, CHECK_EVERY);
            return false;
        };
        if active
            || telemetry.light_on != Some(true)
            || telemetry.spindle_on != Some(false)
            || telemetry.spindle_rpm != Some(0.0)
        {
            idle.since = None;
            return false;
        }
        if idle.attempted {
            return false;
        }
        let since = *idle.since.get_or_insert(now);
        let period = Duration::from_secs(u64::from(minutes) * 60);
        let remaining = period.saturating_sub(now.saturating_duration_since(since));
        if !remaining.is_zero() {
            self.wake_work_light(now, remaining.min(CHECK_EVERY));
            return false;
        }

        // Another operation defers it, without restarting the period.
        let command = MachineCommand::LightOffWhenIdle { connection_id };
        if !availability(&self.state, &Command::Machine(MachineCmd::Command(command.clone()))).allowed {
            self.wake_work_light(now, CHECK_EVERY);
            return false;
        }
        self.state.device.work_light.attempted = true;
        self.send_idle_off(command);
        true
    }

    /// Wakes the UI after `delay` to check again, unless a wake comes sooner already.
    fn wake_work_light(&mut self, now: Instant, delay: Duration) {
        let at = now + delay;
        let idle = &mut self.state.device.work_light;
        if idle.wake_at.is_some_and(|due| due <= at) {
            return;
        }
        idle.wake_at = Some(at);
        let waker = self.waker.clone();
        self.spawn(async move {
            tokio::time::sleep(delay).await;
            waker();
        });
    }

    /// Sends the light off as the user's own command: one task, never retried; a failure shows as
    /// the machine's notice.
    fn send_idle_off(&mut self, command: MachineCommand) {
        let machine = self.services.machine.clone();
        let inbox = self.inbox.clone();
        let task = self.new_task(IDLE_OFF);
        self.state.machine.in_flight = Some((task, IDLE_OFF));
        log::info!("the machine has been idle: turning the work light off");
        self.spawn_machine(task, async move {
            let result = machine.command(command).await;
            inbox.post(Event::Machine { task, op: MachineOp::Command(IDLE_OFF), result }).await;
        });
    }
}
