//! What a flow may do: its commands' availability, whether a subject can start one, and each
//! step kind's rules for going on, on the one rule runner.

use super::*;
use openspindle_ports::FlowReason;
use openspindle_ports::MachineReason;

/// Whether a flow command can be dispatched now, and why not (design §1.3 and §6).
pub(crate) fn flow_availability(state: &AppState, cmd: &FlowCmd) -> Availability {
    // Next waits for the tool it asked for: pending while it is loaded.
    let loading = matches!(cmd, FlowCmd::Next)
        && state.prepare.flow.as_ref().is_some_and(|flow| flow.loading.is_some());
    match (check(state, cmd), loading) {
        (Ok(()), _) => Availability::allowed(),
        (Err(reason), true) => Availability::pending(reason),
        (Err(reason), false) => Availability::unavailable(reason),
    }
}

pub(super) fn check(state: &AppState, cmd: &FlowCmd) -> Result<(), Reason> {
    if let FlowCmd::Start(subject) = cmd {
        eligible(state, subject)?;
        return start_ready(state);
    }
    let flow = state.prepare.flow.as_ref().ok_or(NO_FLOW)?;
    match cmd {
        FlowCmd::Start(_) => Ok(()),
        // Once its job is gone (or never came) Cancel works again; until then Stop.
        FlowCmd::Cancel if run_in_hand(state, flow) => Err(FlowReason::StopFirst.into()),
        // Open until the work offset is back, or putting it back failed.
        FlowCmd::Cancel if matches!(flow.run, FlowRun::Restoring(_)) => Err(RESTORING.into()),
        // What the run stores and keeps is settled once it starts.
        FlowCmd::StoreAs(_) | FlowCmd::SetWorkOffset(_)
            if matches!(
                flow.run,
                FlowRun::Running { .. } | FlowRun::Restoring(_) | FlowRun::Touching(_) | FlowRun::Done(_)
            ) =>
        {
            Err(FlowReason::Started.into())
        }
        FlowCmd::SetWorkOffset(false) if flow.spec.override_forced.is_some() => {
            Err(flow.spec.override_forced.clone().unwrap_or_default().into())
        }
        FlowCmd::SetWorkOffset(false)
            if state.machine.snapshot.telemetry.as_ref().and_then(|t| t.work_origin).is_none() =>
        {
            Err(NO_WORK_OFFSET.into())
        }
        FlowCmd::Cancel | FlowCmd::StoreAs(_) | FlowCmd::SetWorkOffset(_) | FlowCmd::DropPicked => Ok(()),
        FlowCmd::PickStart if flow.step_kind() != Some(StepKind::Position) => {
            Err(FlowReason::PickOnMoveProbe.into())
        }
        FlowCmd::PickStart => match state.flow_start() {
            Some(_) => Ok(()),
            None => Err(FlowReason::NoPlannedStart.into()),
        },
        _ if flow.running() => Err(RUNNING.into()),
        FlowCmd::Back if flow.step == 0 => Err(FlowReason::FirstStep.into()),
        FlowCmd::Back => Ok(()),
        FlowCmd::Next => {
            if flow.step + 1 >= flow.steps().len() {
                return Err(FlowReason::LastStep.into());
            }
            machine_ready(state)?;
            step_gate(state, flow, flow.step_kind())
        }
        FlowCmd::Choose(_) if flow.step_kind() != Some(StepKind::Choose) => {
            Err(FlowReason::ChooseOnChooseStep.into())
        }
        FlowCmd::Choose(choice) => match flow.spec.choices.iter().any(|item| item.target == *choice) {
            true => Ok(()),
            false => Err(FlowReason::NotAChoice.into()),
        },
        FlowCmd::Value { .. } if flow.step_kind() != Some(StepKind::Parameters) => {
            Err(FlowReason::ChangeOnParametersStep.into())
        }
        FlowCmd::Value { key, value } => {
            let row =
                flow.spec.parameters.iter().find(|row| row.key == *key).ok_or(FlowReason::NoSuchValue)?;
            fits(row, value)
        }
        FlowCmd::GoToPicked { z_offset } => {
            if z_offset.is_some_and(|offset| !offset.is_finite() || offset < LEAST_ABOVE) {
                return Err(FlowReason::KeepAbove { millimetres: LEAST_ABOVE }.into());
            }
            if flow.step_kind() != Some(StepKind::Position) {
                return Err(FlowReason::MoveOnPositionStep.into());
            }
            if flow.picked.is_none() {
                return Err(NOT_PICKED.into());
            }
            let command = picked_move(state, flow, *z_offset)?;
            machine_ready(state)?;
            // The machine's answer, the in-flight request and its travel (`availability`).
            let command = Command::Machine(MachineCmd::Command(command));
            let machine = availability(state, &command);
            match machine.allowed {
                true => Ok(()),
                false => Err(machine.reason.unwrap_or_else(|| MachineReason::NotAvailable.into())),
            }
        }
        FlowCmd::Run => {
            if flow.step_kind() != Some(StepKind::Run) {
                return Err(FlowReason::RunOnLastStep.into());
            }
            let touches = flow.spec.run == FlowRunMode::Touches;
            // A run touch by touch never sets the work offset, so it keeps it.
            if !touches && !flow.set_work_offset && work_offset(&state.machine.snapshot).is_none() {
                return Err(NO_WORK_OFFSET.into());
            }
            if state.machine.snapshot.job_active() {
                return Err(JOB_RUNNING.into());
            }
            machine_ready(state)?;
            idle(state)?;
            for (index, kind) in flow.steps().into_iter().enumerate().take(flow.step) {
                step_gate(state, flow, Some(kind))
                    .map_err(|reason| Reason::Step { step: index + 1, reason: Box::new(reason) })?;
            }
            // Compiled for the document, the draft and the connection as they are now, not only
            // as the last pump saw them.
            let key = compile_key(state, flow);
            let current = flow.compiled.as_ref().is_some_and(|compiled| compiled.same(&key));
            match &flow.run {
                FlowRun::Ready { connection, .. } | FlowRun::Touches { connection, .. }
                    if current && *connection == key.connection => {}
                FlowRun::Ready { .. } | FlowRun::Touches { .. } | FlowRun::Idle | FlowRun::Compiling => {
                    return Err(FlowReason::Preparing.into());
                }
                FlowRun::Refused(reason) => return Err(reason.clone()),
                FlowRun::Running { .. } | FlowRun::Restoring(_) | FlowRun::Touching(_) => {
                    return Err(RUNNING.into());
                }
                FlowRun::Done(_) => return Err(FlowReason::Ended.into()),
            }
            if !touches {
                return free(state, state.machine.snapshot.availability_of(AvailabilityKey::Run));
            }
            // Each touch, and each move to one, is the machine's own command.
            let snapshot = &state.machine.snapshot;
            free(state, snapshot.availability_of(AvailabilityKey::ProbeTouch))?;
            free(state, snapshot.availability_of(AvailabilityKey::MoveTo))?;
            match snapshot.telemetry.as_ref().and_then(|t| t.machine) {
                Some(_) => Ok(()),
                None => Err(MachineReason::PositionNotReported.into()),
            }
        }
    }
}

/// Whether any flow could start now, its subject aside: no job running, no flow's run going,
/// and the machine ready (connected, reporting, not in alarm). What every operation's Start
/// shares, which the setup tree samples to know when its menus' Start changes.
pub fn flow_start_ready(state: &AppState) -> Availability {
    match start_ready(state) {
        Ok(()) => Availability::allowed(),
        Err(reason) => Availability::unavailable(reason),
    }
}

pub(super) fn start_ready(state: &AppState) -> Result<(), Reason> {
    if state.machine.snapshot.job_active() {
        return Err(JOB_RUNNING.into());
    }
    if state.prepare.flow.as_ref().is_some_and(Flow::running) {
        return Err(RUNNING.into());
    }
    machine_ready(state)
}

/// Whether the subject's operation, or its strategy on its setup, can run on its own, from the
/// outline (cheap: the tree and the Probing dialog ask every frame); the engine builds its flow
/// only when Start runs.
pub(super) fn eligible(state: &AppState, subject: &FlowSubject) -> Result<(), Reason> {
    let plate = state.workspace.outline.setup(subject.setup()).ok_or(NO_SETUP)?;
    match subject {
        FlowSubject::Operation { operation, .. } => {
            let operation = plate
                .operations
                .iter()
                .find(|item| item.id == *operation)
                .ok_or(FlowReason::OperationGone)?;
            let probing = operation.kind == OperationKind::Probing
                && matches!(
                    operation.task,
                    Some(ProbingTask::Origin | ProbingTask::SingleSurface | ProbingTask::Inspection)
                )
                && operation
                    .strategy
                    .is_some_and(|strategy| interactive_offer(state, strategy) != Some(false));
            match probing {
                true => Ok(()),
                false => Err(NOT_ELIGIBLE.into()),
            }
        }
        FlowSubject::Strategy { strategy, .. } => {
            if let Some(reason) = &plate.probing.unavailable {
                return Err(reason.clone().into());
            }
            let offer = plate
                .probing
                .strategies
                .iter()
                .find(|offer| offer.id == *strategy)
                .ok_or(NOT_INTERACTIVE_STRATEGY)?;
            if let Some(reason) = &offer.run_unavailable {
                return Err(reason.clone().into());
            }
            match offer.interactive {
                true => Ok(()),
                false => Err(NOT_INTERACTIVE_STRATEGY.into()),
            }
        }
    }
}

/// Whether the engine runs `strategy` interactively, as Probing's offers say: the selected
/// setup's, the only ones the outline fills. None without them; Start then asks the engine.
pub(super) fn interactive_offer(state: &AppState, strategy: StrategyId) -> Option<bool> {
    state
        .workspace
        .outline
        .setups
        .iter()
        .flat_map(|plate| plate.probing.strategies.iter())
        .find(|offer| offer.id == strategy)
        .map(|offer| offer.interactive)
}

/// Connected, reporting, and not in alarm.
pub(super) fn machine_ready(state: &AppState) -> Result<(), Reason> {
    let snapshot = &state.machine.snapshot;
    if !snapshot.is_connected() {
        return Err(MachineReason::ConnectFirst.into());
    }
    let telemetry = snapshot.telemetry.as_ref().ok_or(MachineReason::StateNotReported)?;
    match telemetry.state {
        MachineState::Alarm => Err(alarm(snapshot)),
        _ => Ok(()),
    }
}

pub(super) fn idle(state: &AppState) -> Result<(), Reason> {
    match state.machine.snapshot.telemetry.as_ref().map(|telemetry| telemetry.state) {
        Some(MachineState::Idle) => Ok(()),
        _ => Err(MachineReason::WaitIdle.into()),
    }
}

/// The machine's own answer, then refused while another machine request is unanswered.
pub(super) fn free(state: &AppState, machine: Availability) -> Result<(), Reason> {
    if !machine.allowed {
        return Err(machine.reason.unwrap_or_else(|| MachineReason::NotAvailable.into()));
    }
    match &state.machine.in_flight {
        Some((_, label)) => Err(MachineReason::WaitFor { task: label.to_string() }.into()),
        None => Ok(()),
    }
}

/// What the flow step rules test: a flow at one of its steps (None past the last).
#[derive(Clone, Copy)]
pub struct FlowStepSubject<'a> {
    pub state: &'a AppState,
    pub flow: &'a Flow,
    pub kind: Option<StepKind>,
}

/// The flow's steps as rules: what each kind of step needs before the flow goes on from it.
pub struct FlowStepStage<'a>(PhantomData<&'a ()>);

impl<'a> RuleStage for FlowStepStage<'a> {
    const NAME: &'static str = "flow-step";
    type Subject = FlowStepSubject<'a>;
    type Fix = Infallible;
    type Details = Option<Reason>;
}

pub(super) type StepRule<'a> = Rule<FlowStepStage<'a>>;

/// Whether the machine holds the Tool step's tool, or can change to it now; why not.
pub(super) fn tool_held(subject: &FlowStepSubject<'_>) -> Result<(), Reason> {
    let Some(tool) = &subject.flow.spec.tool else { return Ok(()) };
    let telemetry = subject.state.machine.snapshot.telemetry.as_ref();
    if telemetry.and_then(|t| t.tool_number()).map(i64::from) == Some(tool.number) {
        return Ok(());
    }
    let number = i32::try_from(tool.number).unwrap_or(-1);
    let change =
        Command::Machine(MachineCmd::Command(MachineCommand::ChangeTool { tool: f64::from(number) }));
    let available = crate::availability::availability(subject.state, &change);
    match available.allowed {
        true => Ok(()),
        false => Err(available.reason.unwrap_or_else(|| FlowReason::ToolUnchangeable.into())),
    }
}

/// Whether the draft's values fit their rows; the first that does not, and why.
pub(super) fn parameters_fit(flow: &Flow) -> Result<(), Reason> {
    flow.draft.values.iter().try_for_each(|(key, value)| {
        match flow.spec.parameters.iter().find(|row| row.key == *key) {
            Some(row) => fits(row, value),
            None => Ok(()),
        }
    })
}

/// The flow step rules (design §1.3): a step of one kind holds its kind's rules, each chain's
/// in order; the rules of other kinds pass it.
pub fn flow_step_rules<'a>() -> Vec<StepRule<'a>> {
    vec![
        StepRule::error(
            "flow/probe",
            "Probe in the Library",
            "A Tool step loads the probe the run needs from the tool library.",
            |subject, _| subject.kind != Some(StepKind::Tool) || subject.flow.spec.tool.is_some(),
            |_| refused(NO_TOOL),
        )
        .chain("tool"),
        StepRule::error(
            "flow/tool-loading",
            "Tool Loaded",
            "The flow goes on from the Tool step once the tool change Next sent is done.",
            |subject, _| subject.kind != Some(StepKind::Tool) || subject.flow.loading.is_none(),
            |failure| {
                let tool = failure.first.flow.spec.tool.as_ref();
                refused(tool.map_or_else(
                    || Reason::from(String::new()),
                    |tool| FlowReason::LoadingTool { number: tool.number, label: tool.label.clone() }.into(),
                ))
            },
        )
        .chain("tool"),
        StepRule::error(
            "flow/tool-held",
            "Tool Held",
            "The machine holds the step's tool, or can change to it now.",
            |subject, _| subject.kind != Some(StepKind::Tool) || tool_held(subject).is_ok(),
            |failure| RuleText { details: tool_held(failure.first).err(), ..RuleText::problem("") },
        )
        .chain("tool"),
        StepRule::error(
            "flow/choice",
            "Choice Made",
            "A Choose step goes on with one of the run's choices chosen.",
            |subject, _| {
                subject.kind != Some(StepKind::Choose)
                    || subject.flow.draft.choice.as_ref().is_some_and(|choice| {
                        subject.flow.spec.choices.iter().any(|item| item.target == *choice)
                    })
            },
            |_| refused(FlowReason::ChooseFirst),
        ),
        StepRule::error(
            "flow/idle",
            "Machine Idle",
            "The Position step goes on with the machine idle where the user brought the tool.",
            |subject, _| subject.kind != Some(StepKind::Position) || idle(subject.state).is_ok(),
            |failure| RuleText { details: idle(failure.first.state).err(), ..RuleText::problem("") },
        )
        .chain("position"),
        StepRule::error(
            "flow/position-reported",
            "Position Reported",
            "The Position step goes on once the machine reports where it is.",
            |subject, _| {
                subject.kind != Some(StepKind::Position)
                    || subject.state.machine.snapshot.telemetry.as_ref().and_then(|t| t.machine).is_some()
            },
            |_| refused(MachineReason::PositionNotReported),
        )
        .chain("position"),
        StepRule::error(
            "flow/parameters",
            "Values Fit",
            "The Parameters step goes on with every value of its kind, in its range and not locked.",
            |subject, _| subject.kind != Some(StepKind::Parameters) || parameters_fit(subject.flow).is_ok(),
            |failure| RuleText { details: parameters_fit(failure.first.flow).err(), ..RuleText::problem("") },
        ),
    ]
}

/// A flow step rule's failure: its reason, which views word.
fn refused(reason: impl Into<Reason>) -> RuleText<Option<Reason>> {
    RuleText { details: Some(reason.into()), ..RuleText::problem("") }
}

/// Whether the flow goes on from a step of `kind`: the first flow step rule it fails, by its
/// reason.
pub(super) fn step_gate(state: &AppState, flow: &Flow, kind: Option<StepKind>) -> Result<(), Reason> {
    let rules = flow_step_rules();
    let subject = FlowStepSubject { state, flow, kind };
    match run_rules(&rules, [&subject], &RuleRun::default()).first() {
        Some(failure) => Err(failure.explain().details.unwrap_or_else(|| failure.rule.label().into())),
        None => Ok(()),
    }
}

/// Whether `value` fits its row: of its kind, in its range, one of its choices, not locked.
pub(super) fn fits(row: &OperationParam, value: &ParamValue) -> Result<(), Reason> {
    let issue = |kind| Reason::from(ParamIssue { key: row.key.clone(), kind });
    if let Some(locked) = &row.locked {
        return Err(issue(ParamIssueKind::Locked { reason: locked.clone() }));
    }
    let ranged = |number: f64| -> Result<(), Reason> {
        if !number.is_finite() {
            return Err(issue(ParamIssueKind::NotAValue));
        }
        match row.min.is_some_and(|min| number < min) || row.max.is_some_and(|max| number > max) {
            true => {
                Err(issue(ParamIssueKind::OutOfRange { min: row.min, max: row.max, unit: row.unit.clone() }))
            }
            false => Ok(()),
        }
    };
    match (&row.value, value) {
        // An optional number may be emptied, and set again from empty.
        (ParamValue::Number(_) | ParamValue::Unset, ParamValue::Unset) if row.optional => Ok(()),
        (ParamValue::Unset, ParamValue::Number(number)) if row.optional => ranged(*number),
        (ParamValue::Number(_), ParamValue::Number(number)) => ranged(*number),
        (ParamValue::Integer(_), ParamValue::Integer(number)) => ranged(*number as f64),
        (ParamValue::Bool(_), ParamValue::Bool(_)) | (ParamValue::Text(_), ParamValue::Text(_)) => Ok(()),
        (ParamValue::Choice(_), ParamValue::Choice(choice)) => {
            match row.choices.iter().find(|item| item.value == *choice) {
                Some(item) => item.unavailable.as_ref().map_or(Ok(()), |reason| Err(reason.into())),
                None => Err(issue(ParamIssueKind::NotAChoice)),
            }
        }
        (ParamValue::Point(_), ParamValue::Point(point)) => point.iter().try_for_each(|axis| ranged(*axis)),
        (_, ParamValue::Unset) => Err(issue(ParamIssueKind::Required)),
        _ => Err(issue(ParamIssueKind::NotAValue)),
    }
}
