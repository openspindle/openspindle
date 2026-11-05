//! The rules admission holds a request to the machine to: one chain, whose
//! first failure decides; an error refuses the request, a warning defers it until the running
//! program ends.

use std::convert::Infallible;
use std::marker::PhantomData;

use crate::commands::{CommandKind, ControlLimits, MachineCommand, outside_limits};
use crate::job::{JobState, is_job_active};
use crate::snapshot::{Activity, AvailabilityKey, MachineModel};
use crate::telemetry::{MachineState, Telemetry, is_fresh};
use openspindle_rules::{Rule, RuleStage, RuleText};

/// A machine as its firmware identifies it: its model, and whether it changes tools itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    pub model: MachineModel,
    pub atc: bool,
}

/// A firmware's preconditions on the machine's state, which admission consults.
pub trait FirmwareRules: Send + Sync {
    /// Whether the machine reports the state this command needs.
    fn supports(&self, kind: CommandKind, telemetry: &Telemetry, identity: &Identity) -> bool;
    /// Machine-state preconditions for a command, or None.
    fn command(&self, command: &MachineCommand, telemetry: &Telemetry) -> Option<String>;
    fn run(&self, telemetry: &Telemetry) -> Option<String>;
    /// Height maps may also be read while a job waits at a program pause.
    fn read_height_map(&self, telemetry: &Telemetry, job: Option<&JobState>) -> Option<String>;
}

/// Machine-state preconditions for one of the machine's operations, or None.
pub type StateCheck<'a> = &'a (dyn Fn(&Telemetry) -> Option<String> + Send + Sync);

/// What admission decides about a request: it goes now, waits for the running program, or is
/// refused, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Admission {
    Allow,
    Defer(String),
    Refuse(String),
}

/// One of the machine's operations other than a command.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Operation {
    Run,
    ReadAnchors,
    WriteAnchors,
    ReadConfiguration,
    WriteConfiguration,
    ReadHeightMap,
    ReadSwitches,
    Stop,
    Reset,
    Console,
}

impl From<Operation> for AvailabilityKey {
    fn from(operation: Operation) -> Self {
        match operation {
            Operation::Run => Self::Run,
            Operation::ReadAnchors => Self::ReadAnchors,
            Operation::WriteAnchors => Self::WriteAnchors,
            Operation::ReadConfiguration => Self::ReadConfiguration,
            Operation::WriteConfiguration => Self::WriteConfiguration,
            Operation::ReadHeightMap => Self::ReadHeightMap,
            Operation::ReadSwitches => Self::ReadSwitches,
            Operation::Stop => Self::Stop,
            Operation::Reset => Self::Reset,
            Operation::Console => Self::Console,
        }
    }
}

/// A request admission decides on: a command, or one of the machine's other operations.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AdmissionRequest<'a> {
    Command(&'a MachineCommand),
    Operation(Operation),
}

impl AdmissionRequest<'_> {
    pub fn key(&self) -> AvailabilityKey {
        match self {
            Self::Command(command) => command.kind().into(),
            Self::Operation(operation) => (*operation).into(),
        }
    }

    fn is(&self, operation: Operation) -> bool {
        *self == Self::Operation(operation)
    }
}

/// The machine's state as admission reads it.
pub struct AdmissionContext<'a> {
    pub connected: bool,
    pub identity: Option<&'a Identity>,
    pub telemetry: Option<&'a Telemetry>,
    pub now: f64,
    pub activity: Option<&'a Activity>,
    pub lockout: Option<&'a str>,
    /// A program streams: our job is active, or the machine reports player progress.
    pub streaming: bool,
    pub job: Option<&'a JobState>,
    pub rules: &'a dyn FirmwareRules,
    /// Machine-state preconditions for reading stored anchors; None when the machine stores none.
    pub read_anchors: Option<StateCheck<'a>>,
    /// Machine-state preconditions for changing them; None when they cannot be changed.
    pub write_anchors: Option<StateCheck<'a>>,
    pub read_configuration: Option<StateCheck<'a>>,
    pub write_configuration: Option<StateCheck<'a>>,
    /// Machine-state preconditions for reading its switches; None when it does not report them.
    pub read_switches: Option<StateCheck<'a>>,
    /// The ranges the machine's manual controls accept.
    pub limits: &'a ControlLimits,
}

/// A request to the machine, with the machine's state as admission reads it.
pub struct CommandSubject<'a> {
    pub request: AdmissionRequest<'a>,
    pub context: &'a AdmissionContext<'a>,
}

/// What the command rules test: requests, which they refuse or defer and never fix.
pub struct CommandStage<'a>(PhantomData<&'a ()>);

impl<'a> RuleStage for CommandStage<'a> {
    const NAME: &'static str = "command";
    type Subject = CommandSubject<'a>;
    type Fix = Infallible;
    type Details = ();
}

/// A rule admission holds a request to.
pub type CommandRule<'a> = Rule<CommandStage<'a>>;

/// Admission's one chain: the first rule a request breaks decides, and the rules after it
/// assume it passed.
const ADMISSION: &str = "admission";

/// Why a command's values fall outside the machine's control limits; None for other requests.
fn limits_reason(subject: &CommandSubject<'_>) -> Option<String> {
    match subject.request {
        AdmissionRequest::Command(command) => outside_limits(command, subject.context.limits),
        AdmissionRequest::Operation(_) => None,
    }
}

/// Why a streaming program keeps a request from going.
fn running_reason(subject: &CommandSubject<'_>) -> &'static str {
    if subject.request.is(Operation::Run) {
        "A program is already running."
    } else if is_job_active(subject.context.job) {
        "Stop the running job before using this control."
    } else {
        "The machine is running a program. Stop it before using this control."
    }
}

/// Whether Stop has something to stop: a lockout to confirm, an operation in progress, a
/// program, a turning spindle, or a machine that does not freshly report itself at rest (Idle,
/// Alarm or Sleep), which may be moving.
fn has_something_to_stop(context: &AdmissionContext<'_>) -> bool {
    let at_rest = |telemetry: &Telemetry| {
        matches!(telemetry.state, MachineState::Idle | MachineState::Alarm | MachineState::Sleep)
            && telemetry.spindle_on != Some(true)
            && telemetry.spindle_rpm.is_none_or(|rpm| rpm == 0.0)
    };
    context.lockout.is_some()
        || context.activity.is_some()
        || context.streaming
        || is_job_active(context.job)
        || !is_fresh(context.telemetry, context.now)
        || !context.telemetry.is_some_and(at_rest)
}

/// Why the machine's state refuses a request, as the firmware and its anchors say; None without
/// status.
fn state_reason(subject: &CommandSubject<'_>) -> Option<String> {
    let context = subject.context;
    let telemetry = context.telemetry?;
    let check = |check: Option<StateCheck<'_>>| check.and_then(|check| check(telemetry));
    match subject.request {
        AdmissionRequest::Command(command) => context.rules.command(command, telemetry),
        AdmissionRequest::Operation(operation) => match operation {
            Operation::Run => context.rules.run(telemetry),
            Operation::ReadAnchors => check(context.read_anchors),
            Operation::WriteAnchors => check(context.write_anchors),
            Operation::ReadConfiguration => check(context.read_configuration),
            Operation::WriteConfiguration => check(context.write_configuration),
            Operation::ReadHeightMap => context.rules.read_height_map(telemetry, context.job),
            Operation::ReadSwitches => check(context.read_switches),
            // Stop and Reset recover from any machine state; a typed line goes in any machine
            // state, and the firmware answers what it will not run.
            Operation::Stop | Operation::Reset | Operation::Console => None,
        },
    }
}

/// The machine's rules for a request: a chain, whose first failure decides; an error refuses,
/// a warning defers.
pub fn command_rules<'a>() -> Vec<CommandRule<'a>> {
    use Operation::{ReadAnchors, ReadHeightMap, Reset, Stop};
    vec![
        CommandRule::error(
            "machine/connected",
            "Machine connected",
            "Every request goes to a connected machine.",
            |subject, _| subject.context.connected,
            |_| RuleText::problem("Connect a machine first."),
        )
        .chain(ADMISSION),
        CommandRule::error(
            "machine/stop-needed",
            "Something to stop",
            "Stop halts the controller into an alarm, so it goes only while there is something to stop: a program, an operation in progress, a Stop to confirm, a turning spindle, or a machine that is not reporting itself at rest (or not reporting at all). Stopping a machine at rest would only leave it to unlock.",
            |subject, _| !subject.request.is(Stop) || has_something_to_stop(subject.context),
            |_| RuleText::problem("The machine is at rest: there is nothing to stop."),
        )
        .chain(ADMISSION),
        CommandRule::error(
            "machine/anchors-stored",
            "Anchors stored",
            "Anchors are read from a machine that stores them.",
            |subject, _| !subject.request.is(ReadAnchors) || subject.context.read_anchors.is_some(),
            |_| RuleText::problem("This machine does not store anchors."),
        )
        .chain(ADMISSION),
        CommandRule::error(
            "machine/anchors-writable",
            "Anchors changeable",
            "Anchors are changed on a machine that lets them be changed.",
            |subject, _| {
                !subject.request.is(Operation::WriteAnchors) || subject.context.write_anchors.is_some()
            },
            |_| RuleText::problem("This machine's anchors cannot be changed."),
        )
        .chain(ADMISSION),
        CommandRule::error(
            "machine/configuration-supported",
            "Configuration available",
            "The machine must support reading and writing its saved configuration.",
            |subject, _| match subject.request {
                AdmissionRequest::Operation(Operation::ReadConfiguration) => {
                    subject.context.read_configuration.is_some()
                }
                AdmissionRequest::Operation(Operation::WriteConfiguration) => {
                    subject.context.write_configuration.is_some()
                }
                _ => true,
            },
            |_| RuleText::problem("This machine does not support a configuration editor."),
        )
        .chain(ADMISSION),
        CommandRule::error(
            "machine/switches-reported",
            "Switches reported",
            "Switches are read from a machine that reports them.",
            |subject, _| {
                !subject.request.is(Operation::ReadSwitches) || subject.context.read_switches.is_some()
            },
            |_| RuleText::problem("This machine does not report its switches."),
        )
        .chain(ADMISSION),
        CommandRule::error(
            "machine/lockout",
            "Stop confirmed",
            "When an outcome is unknown, nothing but Stop goes until a Stop is confirmed or the machine is connected again. Not Reset either, whose reconnection would clear the lockout unchecked.",
            |subject, _| subject.request.is(Stop) || subject.context.lockout.is_none_or(str::is_empty),
            |failure| RuleText::problem(failure.first.context.lockout.unwrap_or("")),
        )
        .chain(ADMISSION),
        CommandRule::error(
            "machine/fresh-status",
            "Fresh status",
            "Status older than a few seconds is not trusted for any decision. Stop and Reset do not wait for it.",
            |subject, _| {
                subject.request.is(Stop)
                    || subject.request.is(Reset)
                    || is_fresh(subject.context.telemetry, subject.context.now)
            },
            |_| RuleText::problem("Waiting for fresh machine status."),
        )
        .chain(ADMISSION),
        CommandRule::error(
            "machine/control-limits",
            "Within control limits",
            "A command's values stay within the ranges the machine's manual controls accept.",
            |subject, _| limits_reason(subject).is_none_or(|reason| reason.is_empty()),
            |failure| RuleText::problem(limits_reason(failure.first).unwrap_or_default()),
        )
        .chain(ADMISSION),
        CommandRule::error(
            "machine/idle",
            "No operation in progress",
            "The controller runs one operation at a time; nothing queues. Stop ends it.",
            |subject, _| subject.request.is(Stop) || subject.context.activity.is_none(),
            |failure| {
                let label =
                    failure.first.context.activity.map_or("An operation", |activity| activity.label.as_str());
                RuleText::problem(format!("{label} is in progress."))
            },
        )
        .chain(ADMISSION),
        CommandRule::error(
            "machine/reset-while-running",
            "No program under Reset",
            "Reset reboots the controller: it recovers from any machine state, but never under a running program, which Stop ends.",
            |subject, _| !subject.request.is(Reset) || !subject.context.streaming,
            |_| RuleText::problem("Stop the running program before resetting the machine."),
        )
        .chain(ADMISSION),
        CommandRule::error(
            "machine/program-running",
            "No program running",
            "While a program streams, only Stop, Reset, reads and the commands a job takes while it runs go. A change to the machine's settings is not put off until later, nor is a typed line.",
            |subject, _| {
                if !subject.context.streaming {
                    return true;
                }
                match subject.request {
                    AdmissionRequest::Command(command) => command.kind().is_job_concurrent(),
                    AdmissionRequest::Operation(operation) => {
                        matches!(operation, Stop | Reset | ReadAnchors | ReadHeightMap)
                    }
                }
            },
            |failure| RuleText::problem(running_reason(failure.first)),
        )
        .chain(ADMISSION),
        CommandRule::warning(
            "machine/reads-wait",
            "Reads wait for the program",
            "A read asked for while a program streams goes when the program ends. A job waiting at a program pause may read the grid it just probed.",
            |subject, _| {
                let context = subject.context;
                if !context.streaming {
                    return true;
                }
                if subject.request.is(ReadAnchors) {
                    return false;
                }
                let Some(telemetry) = context.telemetry else { return true };
                !subject.request.is(ReadHeightMap)
                    || context.rules.read_height_map(telemetry, context.job).is_none()
            },
            |_| RuleText::problem("Reads when the running program ends."),
        )
        .chain(ADMISSION),
        CommandRule::error(
            "machine/supported",
            "Reported by the machine",
            "A command goes to a machine that reports the state the command needs.",
            |subject, _| {
                let context = subject.context;
                match (subject.request, context.identity, context.telemetry) {
                    (AdmissionRequest::Command(command), Some(identity), Some(telemetry)) => {
                        context.rules.supports(command.kind(), telemetry, identity)
                    }
                    _ => true,
                }
            },
            |_| RuleText::problem("This control is not reported by the machine."),
        )
        .chain(ADMISSION),
        CommandRule::error(
            "machine/state",
            "Machine state",
            "Commands, Run and reads go in the machine states the firmware takes them in.",
            |subject, _| state_reason(subject).is_none_or(|reason| reason.is_empty()),
            |failure| RuleText::problem(state_reason(failure.first).unwrap_or_default()),
        )
        .chain(ADMISSION),
    ]
}
