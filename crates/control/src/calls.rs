//! The calls an automation client makes, answered against the app's core: the same for a
//! headless session and for the running app's control channel.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::{Duration, Instant};

use openspindle_app::{
    AppState, ApprovalId, Command, Core, Effect, Origin, Slot, TaskId, TaskStatus, Work, availability,
    catalog, checks_settled,
};
use openspindle_ports::{JobPhase, MachineState, Words};

use crate::worded;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The calls a client makes.
pub const METHODS: &[&str] = &["commands.list", "command.run", "inspect", "wait"];

/// How long a wait may last at most.
pub const WAIT_MAX: Duration = Duration::from_secs(120);
/// How long a wait lasts when the call does not say.
const WAIT_DEFAULT: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ErrorCode {
    UnknownMethod,
    BadParams,
    /// The command panicked; the app's state is as it was before.
    Internal,
    /// A client's own: the call never reached the app, so sending it again is safe.
    NotRun,
    /// A client's own: the call went out but no answer came back. It may have run: inspect
    /// before sending it again, and never send a machine command again on this alone.
    MayHaveRun,
}

/// Why a call did not run. A command the app refuses is not an error: its reply says why.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CallError {
    pub code: ErrorCode,
    pub message: String,
}

impl CallError {
    pub fn bad_params(message: impl Into<String>) -> Self {
        Self { code: ErrorCode::BadParams, message: message.into() }
    }
}

/// What a call comes to: an answer now, or a wait for the state to reach a condition.
pub enum Answer {
    Now(Result<Value, CallError>),
    Wait(Wait),
}

/// Answers `method` with `params` from `origin`, every reason in its reply as `words` says it to
/// the user. Commands run with `Core::execute` as `origin`; it is the caller's to set from who
/// connected, never from the call.
pub fn answer(core: &mut Core, origin: &Origin, method: &str, params: &Value, words: Words) -> Answer {
    match method {
        "commands.list" => Answer::Now(Ok(commands(core.state(), params, words))),
        "command.run" => Answer::Now(run(core, origin, params, words)),
        "inspect" => Answer::Now(Ok(inspect(core.state(), origin, words))),
        "wait" => match Wait::new(params) {
            Ok(wait) => Answer::Wait(wait),
            Err(error) => Answer::Now(Err(error)),
        },
        _ => Answer::Now(Err(CallError {
            code: ErrorCode::UnknownMethod,
            message: format!("There is no method {method:?}. The methods are {}.", METHODS.join(", ")),
        })),
    }
}

/// `commands.list {filter?}`: every catalog command with its effect, whether it waits for the
/// user's approval, and, for a command that takes no payload, whether it can run now.
fn commands(state: &AppState, params: &Value, words: Words) -> Value {
    let filter = params.get("filter").and_then(Value::as_str).map(str::to_lowercase);
    let rows: Vec<Value> = catalog()
        .iter()
        .filter(|spec| {
            filter
                .as_ref()
                .is_none_or(|f| spec.id.to_lowercase().contains(f) || spec.label.to_lowercase().contains(f))
        })
        .map(|spec| {
            let command = spec.command();
            let now = command.as_ref().map(|cmd| availability(state, cmd));
            json!({
                "id": spec.id,
                "label": spec.label,
                "menu": spec.menu,
                "shortcut": spec.shortcut.map(|s| s.label(false)),
                "effect": spec.effect,
                "needsApproval": matches!(spec.effect, Effect::Machine(_)),
                "takesPayload": command.is_none(),
                "available": now.as_ref().map(|a| a.allowed),
                "reason": now.and_then(|a| a.reason.as_ref().map(words)),
            })
        })
        .collect();
    json!({ "commands": rows })
}

/// `command.run {id, payload?}`: runs the command as `origin`, and replies with what came of it
/// (`Core::execute`'s outcome) and the notices it raised.
///
/// `started` means only that it runs in the background, `needsApproval` that it waits for the
/// user: follow it with `wait` and `inspect`. Never send a machine command again because its
/// reply was lost; read the machine's state first.
fn run(core: &mut Core, origin: &Origin, params: &Value, words: Words) -> Result<Value, CallError> {
    let Some(id) = params.get("id").and_then(Value::as_str) else {
        return Err(CallError::bad_params(
            "Name the command: {\"id\": \"setup.rename\", \"payload\": {…}}; commands.list lists them.",
        ));
    };
    let payload = params.get("payload").cloned().unwrap_or(Value::Null);
    let cmd = Command::from_id(id, payload).map_err(|error| CallError::bad_params(format!("{error}.")))?;
    let effect = cmd.effect();
    let last_notice = core.state().notices.back().map(|n| n.id);
    let origin = origin.clone();
    let outcome = catch_unwind(AssertUnwindSafe(|| core.execute(cmd, origin))).map_err(|_| CallError {
        code: ErrorCode::Internal,
        message: format!("{id} failed inside the app. It is a bug; the log has the details."),
    })?;
    core.pump();
    let notices: Vec<Value> = core
        .state()
        .notices
        .iter()
        .filter(|n| last_notice.is_none_or(|last| n.id > last))
        .map(|notice| worded::notice(notice, words))
        .collect();
    Ok(json!({ "id": id, "effect": effect, "outcome": worded::outcome(&outcome, words), "notices": notices }))
}

/// `inspect`: the project, its toolpaths, the shell, the machine, the job, the requests waiting
/// for approval and how earlier ones ended, and the background tasks, as JSON.
fn inspect(state: &AppState, origin: &Origin, words: Words) -> Value {
    let workspace = &state.workspace;
    let outline = &workspace.outline;
    let toolpaths: serde_json::Map<String, Value> = state
        .toolpaths
        .iter()
        .map(|(plate, slot)| {
            let value = match &slot.slot {
                Slot::Pending => json!({ "status": "pending" }),
                Slot::Ready(data) => json!({
                    "status": "ready",
                    "plan": data.key,
                    "moves": data.kind.len(),
                    "lines": data.program.lines().count(),
                }),
                Slot::Failed(reason) => json!({ "status": "failed", "reason": reason }),
            };
            (plate.as_str().to_owned(), value)
        })
        .collect();
    let approvals: Vec<Value> = state
        .approvals
        .iter()
        .map(|request| {
            json!({
                "request": request.id,
                "origin": request.origin,
                "id": request.command.id(),
                "payload": request.command.payload().ok(),
                "label": request.label,
            })
        })
        .collect();
    let answered: Vec<Value> = state
        .answered
        .iter()
        .map(|(request, answer)| json!({ "request": request, "answer": worded::answer(answer, words) }))
        .collect();
    json!({
        "revision": state.revision,
        "project": {
            "name": outline.name,
            "file": workspace.file,
            "dirty": state.unsaved(),
            "opening": state.work.is(&Work::OpenProject),
            "saving": state.work.is(&Work::SaveProject),
            "canUndo": workspace.history.can_undo(),
            "canRedo": workspace.history.can_redo(),
            "undoStep": workspace.history.undo_step(),
            "redoStep": workspace.history.redo_step(),
            "selected": outline.selected,
            "setups": worded::setups(&outline.setups, words),
        },
        "toolpaths": toolpaths,
        "shell": { "page": state.shell.page, "documents": state.shell.documents, "dialog": state.shell.dialog },
        "view": { "hidden": state.view.hidden, "showRapids": state.view.show_rapids },
        "machine": {
            "snapshot": &*state.machine.snapshot,
            "devices": state.machine.devices,
            "discovering": state.machine.discovering,
        },
        "job": {
            "lastRun": state.job.last_run.as_ref().map(|run| json!({ "id": run.id, "setup": run.setup })),
        },
        "approvals": approvals,
        "answered": answered,
        "tasks": state.tasks.iter().map(|task| worded::task(task, words)).collect::<Vec<_>>(),
        "notices": state.notices.iter().map(|notice| worded::notice(notice, words)).collect::<Vec<_>>(),
        "origin": origin,
    })
}

/// `wait {until, timeoutMs?, …}`: holds once the state reaches a condition, or the time is up.
///
/// - `machine.at` takes `x`, `y` and `z` (machine coordinates, mm; any left out is not checked)
///   and `tolerance` (mm, 0.01 if left out), and holds once the machine is idle there.
/// - `task.done` takes `task`, `approval.answered` takes `request`, and `revision.after` takes
///   `revision`: it holds once the state has moved past it.
/// - `run.checked` holds once Run's checks have their results for the state as it is, passed or
///   not; `inspect` and `commands.list` then say why Run is refused, if it is.
/// - `command.available` takes `id` and `payload` (as `command.run` does) and holds once the
///   command is available now, as `commands.list`'s `available` shows. Agent policy and approval
///   still apply when it is sent.
pub struct Wait {
    until: String,
    condition: Condition,
    started: Instant,
    timeout: Duration,
}

impl Wait {
    fn new(params: &Value) -> Result<Self, CallError> {
        let Some(until) = params.get("until").and_then(Value::as_str) else {
            return Err(CallError::bad_params(format!(
                "Say what to wait for: until is one of {}.",
                CONDITIONS.join(", ")
            )));
        };
        let condition = condition(until, params)?;
        let timeout = params
            .get("timeoutMs")
            .and_then(Value::as_u64)
            .map_or(WAIT_DEFAULT, Duration::from_millis)
            .min(WAIT_MAX);
        Ok(Self { until: until.to_owned(), condition, started: Instant::now(), timeout })
    }

    /// The reply once the condition holds or the time is up; `None` while it still waits.
    pub fn poll(&self, state: &AppState) -> Option<Value> {
        let met = (self.condition)(state);
        let waited = self.started.elapsed();
        (met || waited >= self.timeout).then(|| {
            json!({ "until": self.until, "met": met, "waitedMs": waited.as_millis() as u64, "revision": state.revision })
        })
    }

    /// When it gives up.
    pub fn deadline(&self) -> Instant {
        self.started + self.timeout
    }
}

/// The conditions `wait` takes.
pub const CONDITIONS: &[&str] = &[
    "devices.found",
    "machine.connected",
    "machine.disconnected",
    "machine.idle",
    "machine.at",
    "toolpaths.ready",
    "job.running",
    "job.paused",
    "job.ended",
    "task.done",
    "approval.answered",
    "revision.after",
    "run.checked",
    "command.available",
];

type Condition = Box<dyn Fn(&AppState) -> bool + Send>;

fn condition(until: &str, params: &Value) -> Result<Condition, CallError> {
    let number = |name: &str| {
        params
            .get(name)
            .and_then(Value::as_u64)
            .ok_or_else(|| CallError::bad_params(format!("{until} needs {name}, a number.")))
    };
    Ok(match until {
        "devices.found" => Box::new(|s| !s.machine.devices.is_empty()),
        "machine.connected" => {
            Box::new(|s| s.machine.snapshot.is_connected() && s.machine.snapshot.telemetry.is_some())
        }
        "machine.disconnected" => Box::new(|s| !s.machine.snapshot.is_connected()),
        "machine.idle" => Box::new(idle),
        "machine.at" => {
            let axis = |name: &str| params.get(name).and_then(Value::as_f64);
            let target = [axis("x"), axis("y"), axis("z")];
            let tolerance = axis("tolerance").unwrap_or(0.01).abs();
            Box::new(move |s| {
                let Some(at) = s.machine.snapshot.telemetry.as_ref().and_then(|t| t.machine) else {
                    return false;
                };
                let near = [at.x, at.y, at.z]
                    .into_iter()
                    .zip(target)
                    .all(|(at, want)| want.is_none_or(|want| (at - want).abs() <= tolerance));
                near && idle(s)
            })
        }
        "toolpaths.ready" => Box::new(|s| {
            !s.work.is(&Work::OpenProject)
                && s.selected_toolpath().is_some_and(|slot| !slot.slot.is_pending())
                && s.toolpaths.values().all(|slot| !slot.slot.is_pending())
        }),
        "job.running" => {
            Box::new(|s| s.machine.snapshot.job.as_ref().is_some_and(|job| job.phase == JobPhase::Running))
        }
        "job.paused" => {
            Box::new(|s| s.machine.snapshot.job.as_ref().is_some_and(|job| job.phase == JobPhase::Paused))
        }
        "job.ended" => {
            Box::new(|s| s.machine.snapshot.job.as_ref().is_some_and(|job| job.phase.is_terminal()))
        }
        "task.done" => {
            let task = TaskId(number("task")?);
            Box::new(move |s| {
                s.tasks.iter().any(|record| record.id == task && record.status != TaskStatus::Running)
            })
        }
        "approval.answered" => {
            let request = ApprovalId(number("request")?);
            Box::new(move |s| s.answered.iter().any(|(id, _)| *id == request))
        }
        "revision.after" => {
            let revision = number("revision")?;
            Box::new(move |s| s.revision > revision)
        }
        "run.checked" => Box::new(checks_settled),
        "command.available" => {
            let Some(id) = params.get("id").and_then(Value::as_str) else {
                return Err(CallError::bad_params("command.available needs id, a command's id."));
            };
            let payload = params.get("payload").cloned().unwrap_or(Value::Null);
            let cmd =
                Command::from_id(id, payload).map_err(|error| CallError::bad_params(format!("{error}.")))?;
            Box::new(move |s| availability(s, &cmd).allowed)
        }
        _ => {
            return Err(CallError::bad_params(format!(
                "There is no condition {until:?}. The conditions are {}.",
                CONDITIONS.join(", ")
            )));
        }
    })
}

/// The machine is connected, idle, and neither moving nor running a job, and the app has nothing
/// of its own under way: no machine request unanswered, and no background task running (such as
/// the configuration read it starts after connecting, before the machine reports it).
fn idle(s: &AppState) -> bool {
    let snapshot = &s.machine.snapshot;
    snapshot.telemetry.as_ref().is_some_and(|t| t.state == MachineState::Idle)
        && snapshot.activity.is_none()
        && !snapshot.job_active()
        && s.machine.in_flight.is_none()
        && s.tasks.iter().all(|task| task.status != TaskStatus::Running)
}
