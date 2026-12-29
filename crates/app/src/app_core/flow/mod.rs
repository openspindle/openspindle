//! Interactive flows on the Prepare page: one step machine for every flow. A flow's spec is the
//! engine's data (`WorkspaceEngine::interactive`); each step kind has its rules for going on
//! (`flow_step_rules`, on the one rule runner), which read the snapshot or the draft, never
//! per-flow code. The flow ends in a run of its operation
//! alone (or, for a strategy started from Probing, of one the engine makes for the run, which the
//! setup never holds), compiled with the draft and checked against the machine's dialect off the
//! UI thread, then sent as Job's Run is. Every machine move is a user's command; nothing retries.
//!
//! Whether an operation or a strategy can start a flow is read from the outline (an operation's
//! task and strategy, and whether Probing's offer of that strategy runs interactively), which the
//! tree and the Probing dialog ask every frame (the architect's ruling); Start still asks the
//! engine.
//!
//! While a flow is on, its preview (the moves its run would make, from where the probe is, or
//! from the picked point while its Move waits) is made off the UI thread, one at a time, and the
//! Prepare view draws it in place of the setup's toolpath.

use std::convert::Infallible;
use std::marker::PhantomData;

use openspindle_ports::{
    AgentReason, AvailabilityKey, ChoiceKey, ChoiceTarget, FlowDraft, FlowReason, FlowRunMode, FlowSubject,
    JobPhase, JobState, MachineCommand, MachineReason, MachineState, OperationKind, OperationParam,
    ParamIssue, ParamIssueKind, ParamValue, PrepareResult, ProbingTask, SetupOutline, StrategyId,
};
use openspindle_rules::{Rule, RuleRun, RuleStage, RuleText, run_rules};

// The core's own types and imports (`Core`, `Event`, the ports and the state).
use super::*;
use crate::command::{ArrangeTool, FlowCmd, PickMode};
use crate::state::{CompileKey, Flow, FlowOutcome, FlowPreview, FlowRun, PreviewKey, Restoring, StepKind};

mod gates;
mod prepare;
mod run;

pub(crate) use gates::flow_availability;
pub use gates::flow_start_ready;
use prepare::*;
pub(super) use run::Restore;
use run::*;

const NO_FLOW: FlowReason = FlowReason::NoRunOpen;
const RUNNING: FlowReason = FlowReason::Running;
const NOT_ELIGIBLE: FlowReason = FlowReason::NotEligible;
const NOT_INTERACTIVE_STRATEGY: FlowReason = FlowReason::NotInteractiveStrategy;
const NO_SETUP: FlowReason = FlowReason::SetupGone;
const JOB_RUNNING: MachineReason = MachineReason::JobRunning;
const NOT_PICKED: FlowReason = FlowReason::NotPicked;
/// How far above a picked point Move XYZ stops at least, mm: never straight onto it.
const LEAST_ABOVE: f64 = 2.0;
const NO_MACHINE_POINT: FlowReason = FlowReason::NoMachinePoint;
/// Why a picked point has no machine position on a setup whose anchors were not read from its
/// device: moves are never placed from factory or another device's anchors.
const READ_ANCHORS: MachineReason = MachineReason::ReadMachineAnchorsFirst;
/// A Tool step whose spec names no tool: the setup's table has none the run can hold.
const NO_TOOL: FlowReason = FlowReason::NoProbe;
/// Why an agent's machine request stopped waiting when the user started a flow.
const FLOW_STARTED: AgentReason = AgentReason::UserStartedFlow;
/// Why Override WCS cannot be turned off.
const NO_WORK_OFFSET: FlowReason = FlowReason::NoWorkOffset;
/// Why Move XYZ waits: it goes down from the machine's work offset (G54).
const RESTORING: FlowReason = FlowReason::Restoring;
/// How long a restore waits for the machine to take it after the run, and for the work offset it
/// reports to show it once answered.
const RESTORE_WAIT: Duration = Duration::from_secs(5);
const RESTORE_CHECK: Duration = Duration::from_secs(2);
/// How far the probe moves, at rest, before the preview is made again from where it is, mm.
const PREVIEW_MOVE: f64 = 0.01;

impl Core {
    pub(super) fn flow(&mut self, cmd: FlowCmd) {
        let available = flow_availability(&self.state, &cmd);
        if !available.allowed {
            return self.refuse(available);
        }
        match cmd {
            FlowCmd::Start(subject) => self.flow_start(subject),
            FlowCmd::Next => match self.flow_tool_to_load() {
                Some(tool) => self.flow_load(tool),
                None => self.flow_step(1),
            },
            FlowCmd::Back => self.flow_step(-1),
            FlowCmd::Cancel => {
                self.state.prepare.flow = None;
                self.end_flow_picking();
            }
            FlowCmd::Choose(choice) => self.flow_choose(choice),
            FlowCmd::Value { key, value } => {
                if let Some(flow) = &mut self.state.prepare.flow {
                    let values = &mut flow.draft.values;
                    match values.iter_mut().find(|(changed, _)| *changed == key) {
                        Some((_, kept)) => *kept = value,
                        None => values.push((key, value)),
                    }
                }
            }
            FlowCmd::StoreAs(name) => {
                if let Some(flow) = &mut self.state.prepare.flow {
                    flow.store_as = name.map(|name| name.trim().to_owned()).filter(|name| !name.is_empty());
                }
            }
            FlowCmd::SetWorkOffset(on) => {
                if let Some(flow) = &mut self.state.prepare.flow {
                    flow.set_work_offset = on;
                }
            }
            FlowCmd::DropPicked => {
                if let Some(flow) = &mut self.state.prepare.flow {
                    flow.picked = None;
                    flow.picked_machine = None;
                }
            }
            FlowCmd::GoToPicked { z_offset } => self.flow_go_to_picked(z_offset),
            FlowCmd::PickStart => {
                if let Some(start) = self.state.flow_start() {
                    self.flow_picked(start.table);
                }
            }
            FlowCmd::Run => self.flow_run(),
        }
    }

    /// A new flow for `subject` in place of any other: its setup selected, and its operation (a
    /// strategy's run has none: nothing is), Move and picking ended.
    fn flow_start(&mut self, subject: FlowSubject) {
        let doc = self.state.workspace.doc.clone();
        let Some(spec) = self.services.workspace.interactive(&doc, &subject) else {
            return self.refuse_with(match subject {
                FlowSubject::Operation { .. } => NOT_ELIGIBLE,
                FlowSubject::Strategy { .. } => NOT_INTERACTIVE_STRATEGY,
            });
        };
        let plate = subject.setup();
        if self.state.workspace.outline.selected.as_ref() != Some(plate) {
            self.edit(Edit::SelectSetup(Some(plate.clone())));
        }
        let prepare = &mut self.state.prepare;
        prepare.selection = subject
            .operation()
            .map(|operation| ItemRef::Operation { setup: plate.clone(), operation: operation.clone() })
            .into_iter()
            .collect();
        prepare.arrange = ArrangeTool::None;
        prepare.picking = None;
        prepare.pick_hover = None;
        let draft = FlowDraft { choice: spec.choice, values: Vec::new() };
        let set_work_offset = spec.override_wcs || spec.override_forced.is_some();
        prepare.flow = Some(Flow {
            id: self.state.revision,
            subject,
            spec: Arc::new(spec),
            step: 0,
            draft,
            picked: None,
            picked_machine: None,
            store_as: None,
            set_work_offset,
            loading: None,
            run: FlowRun::Idle,
            preview: FlowPreview::default(),
            compiled: None,
            spec_doc: self.state.workspace.doc.clone(),
        });
        // While a flow is open agents get no machine command (policy), and none waits.
        self.end_agent_requests(FLOW_STARTED, |request| {
            matches!(request.command.effect(), Effect::Machine(_))
        });
    }

    /// On a strategy's Tool step, the probe `id` chosen in the tool library becomes the one its
    /// run takes, in the number the machine needs it in: the flow is built again with it, the
    /// probe kept in the project's library. False where no strategy's flow asks for its tool, or
    /// its strategy cannot probe with it.
    pub(super) fn flow_probe_chosen(&mut self, id: &str) -> bool {
        let flow = self.state.prepare.flow.as_ref().filter(|flow| flow.step_kind() == Some(StepKind::Tool));
        let Some(FlowSubject::Strategy { setup, strategy, variant, .. }) = flow.map(|flow| &flow.subject)
        else {
            return false;
        };
        let subject = FlowSubject::Strategy {
            setup: setup.clone(),
            strategy: *strategy,
            variant: *variant,
            probe: Some(id.to_owned()),
        };
        let mut library = self.state.workspace.outline.tools.clone();
        if !library.iter().any(|tool| tool.id == id) {
            let Some(entry) = self.state.tools.entry(id) else { return false };
            library.push(entry.tool.clone());
            self.edit(Edit::LibraryTools { tools: library, default_tool: None });
        }
        let doc = self.state.workspace.doc.clone();
        let Some(spec) = self.services.workspace.interactive(&doc, &subject) else { return false };
        let Some(number) = spec.tool.as_ref().map(|tool| tool.number) else { return false };
        if let Some(flow) = &mut self.state.prepare.flow {
            flow.subject = subject;
            flow.spec = Arc::new(spec);
            flow.spec_doc = doc;
            flow.compiled = None;
        }
        self.state.device.tool_pick = Some((number, id.to_owned()));
        true
    }

    /// On the Tool step, the tool its run needs where the machine holds another.
    fn flow_tool_to_load(&self) -> Option<i64> {
        let flow = self.state.prepare.flow.as_ref()?;
        if flow.step_kind() != Some(StepKind::Tool) {
            return None;
        }
        let needed = flow.spec.tool.as_ref()?.number;
        let held =
            self.state.machine.snapshot.telemetry.as_ref().and_then(|t| t.tool_number()).map(i64::from);
        (held != Some(needed)).then_some(needed)
    }

    /// Next on the Tool step loads the tool the run needs with the machine's tool change; the
    /// flow goes on once the machine holds it (`flow_follow`).
    fn flow_load(&mut self, tool: i64) {
        let Ok(number) = i32::try_from(tool) else { return };
        self.machine(MachineCmd::Command(MachineCommand::ChangeTool { tool: f64::from(number) }));
        if self.state.machine.in_flight.is_some()
            && let Some(flow) = &mut self.state.prepare.flow
        {
            flow.loading = Some(tool);
        }
    }

    /// While Next loads the tool: on to the next step once the machine holds it and is idle;
    /// the load ends where the change ended without it.
    fn flow_load_follow(&mut self) -> bool {
        let Some(tool) = self.state.prepare.flow.as_ref().and_then(|flow| flow.loading) else { return false };
        if self.state.machine.in_flight.is_some() {
            return false;
        }
        let telemetry = self.state.machine.snapshot.telemetry.as_ref();
        let held = telemetry.and_then(|t| t.tool_number()).map(i64::from);
        let state = telemetry.map(|t| t.state);
        if held == Some(tool) && state == Some(MachineState::Idle) {
            if let Some(flow) = &mut self.state.prepare.flow {
                flow.loading = None;
            }
            self.flow_step(1);
            return true;
        }
        // Waiting for the tool to be installed, or still changing.
        if matches!(state, Some(MachineState::Tool | MachineState::Run)) {
            return false;
        }
        if let Some(flow) = &mut self.state.prepare.flow {
            flow.loading = None;
        }
        true
    }

    /// The next step (`by` 1) or the one before (-1); picking for the flow ends with it.
    fn flow_step(&mut self, by: isize) {
        if let Some(flow) = &mut self.state.prepare.flow {
            flow.step = flow.step.saturating_add_signed(by).min(flow.steps().len().saturating_sub(1));
            flow.picked = None;
            flow.picked_machine = None;
            if flow.step_kind() != Some(StepKind::Run) && !flow.running() {
                flow.run = FlowRun::Idle;
                flow.compiled = None;
            }
        }
        self.end_flow_picking();
    }

    /// A tile chosen: the run's choice, and the operation's own (its `choice_key`, one undo step),
    /// which moves what it probes to that corner; the draft then follows the operation. A
    /// strategy's run has no operation: the choice stays the flow's own.
    fn flow_choose(&mut self, choice: ChoiceTarget) {
        let Some(flow) = &mut self.state.prepare.flow else { return };
        flow.draft.choice = Some(choice);
        let FlowSubject::Operation { setup: plate, operation } = flow.subject.clone() else { return };
        let Some(key) = flow.spec.choice_key.clone() else { return };
        let held = self
            .state
            .workspace
            .outline
            .setup(&plate)
            .and_then(|outline| outline.operations.iter().find(|item| item.id == operation))
            .and_then(|item| item.params.iter().find(|row| row.key == key))
            .map(|row| row.value.clone());
        let value = ParamValue::Choice(ChoiceKey::Target(choice));
        if held.as_ref() == Some(&value) {
            return;
        }
        self.edit(Edit::OperationParam { setup: plate, operation, key, value, expected_revision: None });
    }

    fn end_flow_picking(&mut self) {
        let prepare = &mut self.state.prepare;
        if matches!(prepare.picking, Some(PickMode::Flow { .. } | PickMode::Datum { .. })) {
            prepare.picking = None;
            prepare.pick_hover = None;
        }
    }

    /// A pick for the flow: the point waits for its confirm. It changes nothing in the project.
    /// Its machine position where the setup's table is on the machine
    /// (`SetupOutline::machine_table`), which is known only for anchors read from the setup's
    /// machine: never from factory anchors.
    pub(super) fn flow_picked(&mut self, point: [f64; 3]) {
        let outline = &self.state.workspace.outline;
        let machine =
            self.state.prepare.flow.as_ref().and_then(|flow| {
                outline.setup(flow.subject.setup())?.assembly.machine_table?.to_machine(point)
            });
        if let Some(flow) = &mut self.state.prepare.flow {
            flow.picked = Some(point);
            flow.picked_machine = machine;
        }
        self.end_flow_picking();
    }

    /// Moves the tool over the picked point at a safe height, then down to `z_offset` above it.
    fn flow_go_to_picked(&mut self, z_offset: Option<f64>) {
        let Some(flow) = &self.state.prepare.flow else { return self.refuse_with(NO_FLOW) };
        let command = match picked_move(&self.state, flow, z_offset) {
            Ok(command) => command,
            Err(reason) => return self.refuse_with(reason),
        };
        if let Some(flow) = &mut self.state.prepare.flow {
            flow.picked = None;
            flow.picked_machine = None;
        }
        self.machine(MachineCmd::Command(command));
    }

    /// Keeps the flow on show up to date: its spec with the document, its program with the
    /// draft and the connection while on its Run step, and its run with the machine's job. True
    /// when it changed what the flow shows.
    pub(super) fn flow_follow(&mut self) -> bool {
        if self.flow_load_follow() {
            return true;
        }
        let Some(flow) = &self.state.prepare.flow else { return false };
        match flow.run {
            FlowRun::Running { .. } => return self.flow_run_follow(),
            FlowRun::Restoring(_) => return self.flow_restore_follow(),
            FlowRun::Touching(_) => return self.flow_touch_follow(),
            _ => {}
        }
        let mut changed = false;
        if !flow.spec_doc.same(&self.state.workspace.doc) {
            changed = true;
            let doc = self.state.workspace.doc.clone();
            let operation = flow.subject.operation().is_some();
            match self.services.workspace.interactive(&doc, &flow.subject) {
                Some(spec) => {
                    if let Some(flow) = &mut self.state.prepare.flow {
                        // The choice is the operation's: a tile or a pick of what it probes
                        // changed it there. A strategy's run keeps its own.
                        if spec.choice.is_some() && flow.subject.operation().is_some() {
                            flow.draft.choice = spec.choice;
                        }
                        // A method that cannot only measure keeps Override WCS on.
                        if spec.override_forced.is_some() {
                            flow.set_work_offset = true;
                        }
                        flow.spec = Arc::new(spec);
                        flow.step = flow.step.min(flow.steps().len().saturating_sub(1));
                        flow.spec_doc = doc;
                    }
                }
                None => {
                    self.state.prepare.flow = None;
                    self.end_flow_picking();
                    self.notice(
                        NoticeLevel::Warning,
                        match operation {
                            true => FlowReason::OperationCannotRun,
                            false => FlowReason::StrategyCannotRun,
                        },
                    );
                    return true;
                }
            }
        }
        changed | self.flow_compile_follow() | self.flow_preview_follow()
    }
}

/// The machine command that moves the tool to the flow's picked point: up to the clearance height
/// and over its machine X and Y (placed from the anchors read from the device), then, with
/// `z_offset`, down to that far above it. Its Z is from the machine's work offset (G54), whose
/// Z is the setup's work origin and carries the tool's length offset: the point's height above
/// the work origin, above G54's Z. Machine Z grows upwards (the Z1's travel ends at its top),
/// so above is `+ z_offset`.
fn picked_move(state: &AppState, flow: &Flow, z_offset: Option<f64>) -> Result<MachineCommand, Reason> {
    let plate = state.workspace.outline.setup(flow.subject.setup());
    let table = plate.and_then(|plate| plate.assembly.machine_table);
    // Its machine Z needs the tool setter's reading; its X and Y only the anchors read.
    let [x, y] = match (flow.picked_machine, table, flow.picked) {
        (Some([x, y, _]), _, _) => [x, y],
        (None, Some(table), Some(picked)) => {
            let [x, y, _] = table.frame.apply(picked);
            [x, y]
        }
        (None, table, _) => {
            return Err(if table.is_some() { NO_MACHINE_POINT.into() } else { READ_ANCHORS.into() });
        }
    };
    // Z from the same machine position as X and Y: the point's height in machine coordinates,
    // for the tool the setup's setter reading measured, which must be the tool in the spindle.
    let z = match z_offset {
        None => None,
        Some(offset) => {
            let point = flow.picked_machine.ok_or(NO_MACHINE_POINT)?;
            if !measured_in_spindle(state, table) {
                return Err(FlowReason::SetterNotOfTool.into());
            }
            Some(point[2] + offset)
        }
    };
    Ok(MachineCommand::MoveTo { x, y, z, approach: None })
}

/// Whether the setup's table Z (`table`) is the tool in the spindle's: the setup follows the
/// machine's latest tool setter reading, and that reading is of the tool the machine reports in
/// its spindle. A machine Z for another tool puts a longer tool's tip lower than the point.
fn measured_in_spindle(
    state: &AppState,
    table: Option<openspindle_ports::project::setup::TableOnMachine>,
) -> bool {
    let snapshot = &state.machine.snapshot;
    let spindle = snapshot.telemetry.as_ref().and_then(|telemetry| telemetry.tool);
    match (snapshot.tool_setter.as_ref(), table.and_then(|table| table.setter_read_at), spindle) {
        (Some(reading), Some(read_at), Some(tool)) => {
            reading.read_at == read_at && reading.tool as f64 == tool
        }
        _ => false,
    }
}
