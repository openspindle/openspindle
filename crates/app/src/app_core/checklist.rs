//! The run checklist: the eight checks before Run, each with its status,
//! reason and fix, in the order a user resolves them: machine access, the setup, then the machine
//! itself.
//!
//! Each check is a chain of Run's check rules (`run_check_rules`, on the one rule runner): its
//! wait gates, whose failure leaves it pending, then the rules it fails by (errors) or passes
//! with a warning by. Present names the checks and words their status.
//!
//! [`run_checklist`] is pure over the state. `availability` refuses Run with its blocker until
//! every check passes, for every origin, and the Job panel draws the same evaluation. The
//! checklist only explains and refuses: a fix is a command the user dispatches with its button,
//! and the one fix that talks to the machine (Read anchors) is a read, gated by availability.
//!
//! Two inputs come from the background and are kept in [`RunChecks`], each under the key of what
//! it was worked out for, so a stale one reads as pending rather than as a pass: what Run's rules
//! find of the setup against the connected machine (`ToolpathProvider::run_failures`, refreshed
//! on the UI thread when its inputs change), and the firmware dialect's check of the program
//! (`MachinePort::prepare`, a task per plan and connection).

use std::marker::PhantomData;
use std::sync::Arc;

use openspindle_ports::{
    AvailabilityKey, ConnectionStatus, DiagnosticAction, DiagnosticLevel, DiagnosticSubject, ItemRef,
    PlanKey, PrepareResult, ProgramStart, RunCheckGroup, SetupId, ToolpathData, ToolpathDiagnostic,
    WorkspaceDoc,
};

use super::run::start_line;

use openspindle_rules::{
    Finding, Offer, ReportedSeverity, Rule, RuleFixes, RuleRun, RuleStage, RuleText, run_rules,
};

// The core's own types and imports (`Core`, `Event`, the ports and the state).
use super::*;

/// One of Run's checks, in the order they show.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CheckId {
    Device,
    Program,
    Tools,
    Operations,
    DesignRules,
    Setup,
    Transfer,
    Machine,
}

impl CheckId {
    /// Every check, in the order they show.
    pub const ALL: [Self; 8] = [
        Self::Device,
        Self::Program,
        Self::Tools,
        Self::Operations,
        Self::DesignRules,
        Self::Setup,
        Self::Transfer,
        Self::Machine,
    ];

    /// A stable name, for ids.
    pub fn key(self) -> &'static str {
        match self {
            Self::Device => "device",
            Self::Program => "program",
            Self::Tools => "tools",
            Self::Operations => "operations",
            Self::DesignRules => "design-rules",
            Self::Setup => "setup",
            Self::Transfer => "transfer",
            Self::Machine => "machine",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CheckStatus {
    Pass,
    Fail,
    /// It waits for something else first (a setup, a device, a result).
    Pending,
}

/// What a check offers to resolve it: where the fix is made, or the machine read that makes it.
/// Present words each.
#[derive(Clone, Debug, PartialEq)]
pub enum RunFix {
    /// Opens the Device page.
    OpenDevice,
    /// Opens Prepare.
    OpenPrepare,
    /// Opens Prepare at an operation.
    OpenOperation(ItemRef),
    /// Opens Prepare to assign a tool.
    AssignTool,
    /// Reads the anchors the connected machine stores, for the setup (`ReadSetupAnchors`).
    ReadAnchors { setup: SetupId },
    /// Opens the height map the machine applies.
    HeightMap,
    /// Shows the setup's design rule results in Prepare, at the operation of the first when it is
    /// about one.
    DesignRules { operation: Option<ItemRef> },
}

impl RunFix {
    /// The command its button dispatches, and those that follow it in order (a page change
    /// after selecting what the fix leads to).
    pub fn commands(&self) -> (Command, Vec<Command>) {
        let project = || Command::Shell(ShellCmd::OpenDocument(DocumentSubject::Project));
        let select = |item: &ItemRef| {
            Command::Prepare(PrepareCmd::Select { items: vec![item.clone()], mode: SelectMode::Replace })
        };
        match self {
            Self::OpenDevice => (Command::Shell(ShellCmd::SetPage(Page::Device)), Vec::new()),
            Self::OpenPrepare | Self::AssignTool => (project(), Vec::new()),
            Self::OpenOperation(item) => (select(item), vec![project()]),
            Self::ReadAnchors { setup: plate } => {
                (Command::Prepare(PrepareCmd::ReadSetupAnchors(plate.clone())), Vec::new())
            }
            Self::HeightMap => (Command::Shell(ShellCmd::OpenDialog(Dialog::HeightMap)), Vec::new()),
            Self::DesignRules { operation: None } => {
                (Command::Prepare(PrepareCmd::DesignRules(true)), vec![project()])
            }
            Self::DesignRules { operation: Some(item) } => {
                (select(item), vec![Command::Prepare(PrepareCmd::DesignRules(true)), project()])
            }
        }
    }
}

/// A problem a check lists, and what resolves it in words.
#[derive(Clone, Debug, PartialEq)]
pub struct RunIssue {
    pub level: DiagnosticLevel,
    pub problem: Reason,
    pub suggestion: Option<String>,
}

/// One check as it stands.
#[derive(Clone, Debug, PartialEq)]
pub struct RunCheck {
    pub id: CheckId,
    pub status: CheckStatus,
    /// Why it fails, when the machine, the compiler or the dialect says; never on a pass or a wait.
    pub reason: Option<Reason>,
    /// A pass with problems listed: Run is allowed, but they are worth a look first.
    pub warning: bool,
    pub fix: Option<RunFix>,
    /// The problems behind it.
    pub issues: Vec<RunIssue>,
}

impl RunCheck {
    fn pass(id: CheckId) -> Self {
        Self { id, status: CheckStatus::Pass, reason: None, warning: false, fix: None, issues: Vec::new() }
    }

    fn pending(id: CheckId) -> Self {
        Self { id, status: CheckStatus::Pending, reason: None, warning: false, fix: None, issues: Vec::new() }
    }

    /// Passes without a warning: folded away with the others that do.
    pub fn folds(&self) -> bool {
        self.status == CheckStatus::Pass && !self.warning
    }
}

/// Every check, and what they add up to.
#[derive(Clone, Debug, PartialEq)]
pub struct RunChecklist {
    pub checks: Vec<RunCheck>,
    /// Every check passes: the only condition under which Run is offered.
    pub ready: bool,
    /// Why Run is unavailable: the first check that does not pass, "Label: reason", or "Label:
    /// Failed" or "Label: Pending" without one.
    pub blocker: Option<Reason>,
    /// The files the checked program is sent as (1 when it is sent whole).
    pub parts: usize,
}

/// What the checklist keeps from the background (`JobView::checks`).
#[derive(Clone, Debug, Default)]
pub struct RunChecks {
    /// What Run's rules found of the setup against the machine, and what they were found for.
    pub failures: Option<(FailuresKey, Arc<[ToolpathDiagnostic]>)>,
    /// The dialect's check of the selected setup's ready program.
    pub program: Option<ProgramCheck>,
    /// What these were brought up to date for last.
    seen: Option<Seen>,
}

/// The inputs the checks were refreshed for: the snapshot (held, so its address is not reused),
/// the document, the selected setup and its plan. Compared without allocating.
#[derive(Clone, Debug)]
struct Seen {
    snapshot: Arc<MachineSnapshot>,
    doc: WorkspaceDoc,
    plate: Option<SetupId>,
    /// The selected setup's plan key, generation and whether it is ready.
    plan: Option<(PlanKey, u64, bool)>,
    start: Option<u64>,
}

impl Seen {
    fn plan(state: &AppState) -> Option<(PlanKey, u64, bool)> {
        state.selected_toolpath().map(|slot| (slot.key, slot.generation, slot.ready().is_some()))
    }

    fn is_current(&self, state: &AppState) -> bool {
        Arc::ptr_eq(&self.snapshot, &state.machine.snapshot)
            && self.doc.same(&state.workspace.placed)
            && self.plate.as_ref() == state.workspace.outline.selected.as_ref()
            && self.plan == Self::plan(state)
            && self.start == start_line(state)
    }

    fn of(state: &AppState) -> Self {
        Self {
            snapshot: state.machine.snapshot.clone(),
            doc: state.workspace.placed.clone(),
            plate: state.workspace.outline.selected.clone(),
            plan: Self::plan(state),
            start: start_line(state),
        }
    }
}

/// What Run's rules are tested against: the document, the setup, and what the machine reports
/// that they read.
#[derive(Clone, Debug)]
pub struct FailuresKey {
    doc: WorkspaceDoc,
    plate: Option<SetupId>,
    connection: Option<String>,
    status: ConnectionStatus,
    anchors: Option<u64>,
    compensation: Option<u64>,
}

impl FailuresKey {
    fn of(state: &AppState) -> Self {
        let snapshot = &state.machine.snapshot;
        let telemetry = snapshot.telemetry.as_ref();
        Self {
            doc: state.workspace.placed.clone(),
            plate: state.workspace.outline.selected.clone(),
            connection: snapshot.connection.id.clone(),
            status: snapshot.connection.status,
            anchors: snapshot.anchors.value.as_ref().map(|anchors| anchors.fetched_at.to_bits()),
            compensation: telemetry.and_then(|t| t.compensation).map(f64::to_bits),
        }
    }

    fn same(&self, other: &Self) -> bool {
        self.doc.same(&other.doc)
            && self.plate == other.plate
            && self.connection == other.connection
            && self.status == other.status
            && self.anchors == other.anchors
            && self.compensation == other.compensation
    }
}

/// The dialect's check of one program, on one connection.
#[derive(Clone, Debug)]
pub struct ProgramCheck {
    pub plan: PlanKey,
    pub connection: Option<String>,
    /// The line it was checked to start from, when not the first.
    pub start: Option<u64>,
    pub result: Slot<Arc<PrepareResult>>,
}

impl ProgramCheck {
    fn is_for(&self, plan: PlanKey, connection: &Option<String>, start: Option<u64>) -> bool {
        self.plan == plan && self.connection == *connection && self.start == start
    }
}

/// What Run's check rules test: the app as it is, for the selected setup and the connected
/// machine.
#[derive(Clone, Copy)]
pub struct RunCheckSubject<'a> {
    pub state: &'a AppState,
}

/// What a check rule's failure says for the checklist: the check it is one of, whether the check
/// waits for something first rather than fails, why it fails where the machine, the compiler or
/// the dialect says, and the problems behind it.
#[derive(Clone, Debug, PartialEq)]
pub struct CheckDetails {
    pub check: CheckId,
    pub waits: bool,
    pub reason: Option<Reason>,
    pub issues: Vec<RunIssue>,
}

/// Run's checks as rules: one chain per check, its wait gates before the rules it fails or
/// warns by; what a failure offers is the check's fix.
pub struct RunCheckStage<'a>(PhantomData<&'a ()>);

impl<'a> RuleStage for RunCheckStage<'a> {
    const NAME: &'static str = "run-check";
    type Subject = RunCheckSubject<'a>;
    type Fix = RunFix;
    type Details = CheckDetails;
}

type CheckRule<'a> = Rule<RunCheckStage<'a>>;

/// A check's words for a failure: Pending while it waits, else Failed, and its reason.
fn said(
    check: CheckId,
    waits: bool,
    reason: Option<Reason>,
    issues: Vec<RunIssue>,
) -> RuleText<CheckDetails> {
    let problem = if waits { "Pending" } else { "Failed" }.to_owned();
    RuleText { problem, advice: None, worst: None, details: CheckDetails { check, waits, reason, issues } }
}

/// A check waiting for something first.
fn waiting(check: CheckId) -> RuleText<CheckDetails> {
    said(check, true, None, Vec::new())
}

/// A check failing for `reason`, where something says why.
fn failing(check: CheckId, reason: Option<impl Into<Reason>>) -> RuleText<CheckDetails> {
    said(check, false, reason.map(Into::into), Vec::new())
}

/// A check failing or warning by the problems behind it, listed: its errors first, so that its
/// fix (its first error's, `listed_fix`) is on the line it resolves.
fn listing(check: CheckId, diagnostics: &[&ToolpathDiagnostic]) -> RuleText<CheckDetails> {
    let mut issues: Vec<RunIssue> = diagnostics.iter().map(|d| issue(d)).collect();
    issues.sort_by_key(|issue| issue.level != DiagnosticLevel::Error);
    said(check, false, None, issues)
}

/// What a check offers: `fix` for its failure.
fn offering<'a>(offer: Offer<RunCheckStage<'a>>) -> RuleFixes<RunCheckStage<'a>> {
    RuleFixes { offer, apply: None }
}

/// The selected program's diagnostics that a check counts (`group`), once it is ready.
fn of_group(state: &AppState, group: RunCheckGroup) -> Vec<&ToolpathDiagnostic> {
    state
        .selected_toolpath()
        .into_iter()
        .flat_map(ToolpathSlot::diagnostics)
        .filter(|d| d.check == group)
        .collect()
}

/// What Run's rules found against the machine that the Setup check counts.
fn machine_failures(state: &AppState) -> Vec<&ToolpathDiagnostic> {
    fresh_failures(state)
        .into_iter()
        .flat_map(|failures| failures.iter())
        .filter(|d| d.check == RunCheckGroup::Machine)
        .collect()
}

/// The setup chain's failure as Run's rules found it: no setup, or one without operations it
/// machines.
fn setup_chain(state: &AppState) -> Option<&ToolpathDiagnostic> {
    fresh_failures(state)
        .and_then(|failures| failures.iter().find(|failure| failure.check == RunCheckGroup::Program))
}

fn errors_in(diagnostics: &[&ToolpathDiagnostic]) -> bool {
    diagnostics.iter().any(|d| d.level == DiagnosticLevel::Error)
}

/// The fix of a check that lists diagnostics: its first error's, else its first's.
fn listed_fix(state: &AppState, diagnostics: &[&ToolpathDiagnostic]) -> Vec<RunFix> {
    let Some(plate) = state.workspace.outline.selected.as_ref() else { return Vec::new() };
    let first = diagnostics.iter().find(|d| d.level == DiagnosticLevel::Error).or(diagnostics.first());
    first.map(|first| fix_for(plate, first)).into_iter().collect()
}

/// The design rules' fix: Show in Prepare, at the operation of the first result.
fn design_rules_fix(state: &AppState) -> Vec<RunFix> {
    let Some(plate) = state.workspace.outline.selected.as_ref() else { return Vec::new() };
    let violations = of_group(state, RunCheckGroup::DesignRules);
    violations
        .first()
        .map(|first| RunFix::DesignRules { operation: operation_of(plate, first) })
        .into_iter()
        .collect()
}

fn has_setup(state: &AppState) -> bool {
    state.workspace.outline.selected.is_some()
}

fn slot_of(state: &AppState) -> Option<&Slot<Arc<ToolpathData>>> {
    state.selected_toolpath().map(|slot| &slot.slot)
}

/// Whether the selected program is ready, not empty and without errors: what the dialect checks.
fn compiles(state: &AppState) -> bool {
    state.selected_toolpath().is_some_and(|slot| {
        slot.ready().is_some_and(|data| !data.program.is_empty()) && !has_errors(slot.diagnostics())
    })
}

fn dialect(state: &AppState) -> Option<&ProgramCheck> {
    program_check(state, state.selected_toolpath().and_then(ToolpathSlot::ready))
}

/// Run's check rules, in the checklist's order: each check's chain is named by its key.
pub fn run_check_rules<'a>() -> Vec<CheckRule<'a>> {
    use CheckId::{DesignRules, Device, Machine, Operations, Program, Setup, Tools, Transfer};
    vec![
        // Connection
        CheckRule::error(
            "run/device-connecting",
            "Connection",
            "Run waits while the machine connects.",
            |subject, _| subject.state.machine.snapshot.connection.status != ConnectionStatus::Connecting,
            |_| waiting(Device),
        )
        .chain(Device.key()),
        CheckRule::error(
            "run/device-connected",
            "Connection",
            "Run sends the program to a connected machine; the device card is where one is connected.",
            |subject, _| subject.state.machine.snapshot.connection.status == ConnectionStatus::Connected,
            |failure| failing(Device, failure.first.state.machine.snapshot.connection.error.clone()),
        )
        .chain(Device.key()),
        // Program
        CheckRule::error(
            "run/program-setup-chain",
            "Program",
            "Run's rules find a setup to run, with operations it machines.",
            |subject, _| setup_chain(subject.state).is_none(),
            |failure| failing(Program, setup_chain(failure.first.state).map(|failure| failure.message.clone())),
        )
        .chain(Program.key())
        .fixes(offering(|_| vec![RunFix::OpenPrepare])),
        CheckRule::error(
            "run/program-setup",
            "Program",
            "The program is the selected setup's.",
            |subject, _| has_setup(subject.state),
            |_| waiting(Program),
        )
        .chain(Program.key()),
        CheckRule::error(
            "run/program-compiled",
            "Program",
            "The selected setup's program compiles.",
            |subject, _| !matches!(slot_of(subject.state), Some(Slot::Failed(_))),
            |failure| {
                let error = match slot_of(failure.first.state) {
                    Some(Slot::Failed(error)) => Some(error.clone()),
                    _ => None,
                };
                failing(Program, error)
            },
        )
        .chain(Program.key())
        .fixes(offering(|_| vec![RunFix::OpenPrepare])),
        CheckRule::error(
            "run/program-ready",
            "Program",
            "Run waits for the selected setup's program.",
            |subject, _| matches!(slot_of(subject.state), Some(Slot::Ready(_))),
            |_| waiting(Program),
        )
        .chain(Program.key()),
        CheckRule::error(
            "run/program-errors",
            "Program",
            "What compiling reports of the program blocks Run where it is an error.",
            |subject, _| !errors_in(&of_group(subject.state, RunCheckGroup::Program)),
            |failure| listing(Program, &of_group(failure.first.state, RunCheckGroup::Program)),
        )
        .chain(Program.key())
        .fixes(offering(|failure| listed_fix(failure.first.state, &of_group(failure.first.state, RunCheckGroup::Program)))),
        CheckRule::warning(
            "run/program-warnings",
            "Program",
            "What compiling warns of the program is worth a look before Run.",
            |subject, _| of_group(subject.state, RunCheckGroup::Program).is_empty(),
            |failure| listing(Program, &of_group(failure.first.state, RunCheckGroup::Program)),
        )
        .chain(Program.key())
        .fixes(offering(|failure| listed_fix(failure.first.state, &of_group(failure.first.state, RunCheckGroup::Program)))),
        // Tools
        CheckRule::error(
            "run/tools-setup",
            "Tools",
            "The tools are the selected setup's.",
            |subject, _| has_setup(subject.state),
            |_| waiting(Tools),
        )
        .chain(Tools.key()),
        CheckRule::error(
            "run/tools-errors",
            "Tools",
            "A tool table entry the program needs and the library cannot fill blocks Run.",
            |subject, _| !errors_in(&of_group(subject.state, RunCheckGroup::Tools)),
            |failure| listing(Tools, &of_group(failure.first.state, RunCheckGroup::Tools)),
        )
        .chain(Tools.key())
        .fixes(offering(|failure| listed_fix(failure.first.state, &of_group(failure.first.state, RunCheckGroup::Tools)))),
        CheckRule::warning(
            "run/tools-warnings",
            "Tools",
            "What the tool rules warn of is worth a look before Run.",
            |subject, _| of_group(subject.state, RunCheckGroup::Tools).is_empty(),
            |failure| listing(Tools, &of_group(failure.first.state, RunCheckGroup::Tools)),
        )
        .chain(Tools.key())
        .fixes(offering(|failure| listed_fix(failure.first.state, &of_group(failure.first.state, RunCheckGroup::Tools)))),
        // Operations
        CheckRule::error(
            "run/operations-setup",
            "Operations",
            "The operations are the selected setup's.",
            |subject, _| has_setup(subject.state),
            |_| waiting(Operations),
        )
        .chain(Operations.key()),
        CheckRule::error(
            "run/operations-errors",
            "Operations",
            "What the operation rules find blocks Run where it is an error.",
            |subject, _| !errors_in(&of_group(subject.state, RunCheckGroup::Operations)),
            |failure| listing(Operations, &of_group(failure.first.state, RunCheckGroup::Operations)),
        )
        .chain(Operations.key())
        .fixes(offering(|failure| {
            listed_fix(failure.first.state, &of_group(failure.first.state, RunCheckGroup::Operations))
        })),
        CheckRule::warning(
            "run/operations-warnings",
            "Operations",
            "What the operation rules warn of is worth a look before Run.",
            |subject, _| of_group(subject.state, RunCheckGroup::Operations).is_empty(),
            |failure| listing(Operations, &of_group(failure.first.state, RunCheckGroup::Operations)),
        )
        .chain(Operations.key())
        .fixes(offering(|failure| {
            listed_fix(failure.first.state, &of_group(failure.first.state, RunCheckGroup::Operations))
        })),
        // Design Rules
        CheckRule::error(
            "run/design-rules-ready",
            "Design Rules",
            "The design rules are checked once the selected setup's program is ready.",
            |subject, _| {
                has_setup(subject.state) && subject.state.selected_toolpath().and_then(ToolpathSlot::ready).is_some()
            },
            |_| waiting(DesignRules),
        )
        .chain(DesignRules.key()),
        CheckRule::error(
            "run/design-rules-errors",
            "Design Rules",
            "The design rules the setup's moves and its operations' NC break block Run where they are errors.",
            |subject, _| !errors_in(&of_group(subject.state, RunCheckGroup::DesignRules)),
            |failure| listing(DesignRules, &of_group(failure.first.state, RunCheckGroup::DesignRules)),
        )
        .chain(DesignRules.key())
        .fixes(offering(|failure| design_rules_fix(failure.first.state))),
        CheckRule::warning(
            "run/design-rules-warnings",
            "Design Rules",
            "The design rules the setup's moves and its operations' NC break are worth a look before Run.",
            |subject, _| of_group(subject.state, RunCheckGroup::DesignRules).is_empty(),
            |failure| listing(DesignRules, &of_group(failure.first.state, RunCheckGroup::DesignRules)),
        )
        .chain(DesignRules.key())
        .fixes(offering(|failure| design_rules_fix(failure.first.state))),
        // Setup
        CheckRule::error(
            "run/setup-setup",
            "Setup",
            "The setup is the selected setup's.",
            |subject, _| has_setup(subject.state),
            |_| waiting(Setup),
        )
        .chain(Setup.key()),
        CheckRule::error(
            "run/setup-connected",
            "Setup",
            "The setup is checked against a connected machine.",
            |subject, _| subject.state.machine.snapshot.is_connected(),
            |_| waiting(Setup),
        )
        .chain(Setup.key()),
        CheckRule::error(
            "run/setup-checked",
            "Setup",
            "Run waits for Run's rules to check the setup against the machine as it is.",
            |subject, _| fresh_failures(subject.state).is_some(),
            |_| waiting(Setup),
        )
        .chain(Setup.key()),
        CheckRule::error(
            "run/setup-errors",
            "Setup",
            "What Run's rules find of the setup against the connected machine blocks Run where it is an error.",
            |subject, _| !errors_in(&machine_failures(subject.state)),
            |failure| listing(Setup, &machine_failures(failure.first.state)),
        )
        .chain(Setup.key())
        .fixes(offering(|failure| listed_fix(failure.first.state, &machine_failures(failure.first.state)))),
        CheckRule::warning(
            "run/setup-warnings",
            "Setup",
            "What Run's rules warn of the setup against the connected machine is worth a look before Run.",
            |subject, _| machine_failures(subject.state).is_empty(),
            |failure| listing(Setup, &machine_failures(failure.first.state)),
        )
        .chain(Setup.key())
        .fixes(offering(|failure| listed_fix(failure.first.state, &machine_failures(failure.first.state)))),
        // Transfer
        CheckRule::error(
            "run/transfer-compiled",
            "Transfer",
            "The dialect checks a program that is ready, not empty and without errors.",
            |subject, _| compiles(subject.state),
            |_| waiting(Transfer),
        )
        .chain(Transfer.key()),
        CheckRule::error(
            "run/transfer-checked",
            "Transfer",
            "Run waits for the machine's dialect to check the program on this connection.",
            |subject, _| dialect(subject.state).is_some_and(|check| !matches!(check.result, Slot::Pending)),
            |_| waiting(Transfer),
        )
        .chain(Transfer.key()),
        CheckRule::error(
            "run/transfer-accepted",
            "Transfer",
            "The machine's dialect takes the program as it is sent.",
            |subject, _| {
                dialect(subject.state).is_some_and(|check| {
                    matches!(&check.result, Slot::Ready(result) if matches!(result.as_ref(), PrepareResult::Prepared { .. }))
                })
            },
            |failure| {
                // The dialect's message names the line itself.
                let reason = dialect(failure.first.state).and_then(|check| match &check.result {
                    Slot::Failed(error) => Some(error.clone()),
                    Slot::Ready(result) => match result.as_ref() {
                        PrepareResult::Refused { error, .. } => Some(error.clone()),
                        PrepareResult::Prepared { .. } => None,
                    },
                    Slot::Pending => None,
                });
                failing(Transfer, reason)
            },
        )
        .chain(Transfer.key()),
        // Machine
        CheckRule::error(
            "run/machine-connected",
            "Machine",
            "The machine's own answer to Run is asked of a connected machine.",
            |subject, _| subject.state.machine.snapshot.is_connected(),
            |_| waiting(Machine),
        )
        .chain(Machine.key()),
        CheckRule::error(
            "run/machine-allows",
            "Machine",
            "The machine allows Run.",
            |subject, _| subject.state.machine.snapshot.availability_of(AvailabilityKey::Run).allowed,
            |failure| failing(Machine, failure.first.state.machine.snapshot.availability_of(AvailabilityKey::Run).reason),
        )
        .chain(Machine.key())
        .fixes(offering(|_| vec![RunFix::OpenDevice])),
    ]
}

/// A check as its rules found it: passed where none failed, pending where a wait gate failed,
/// failed by an error, passed with a warning by a warning.
fn check_of(id: CheckId, findings: &[Finding<RunFix, CheckDetails>]) -> RunCheck {
    let Some(finding) = findings.iter().find(|finding| finding.text.details.check == id) else {
        return RunCheck::pass(id);
    };
    let details = &finding.text.details;
    if details.waits {
        return RunCheck::pending(id);
    }
    let failed = finding.severity == ReportedSeverity::Error;
    RunCheck {
        id,
        status: if failed { CheckStatus::Fail } else { CheckStatus::Pass },
        reason: details.reason.clone(),
        warning: !failed,
        fix: finding.fixes.first().cloned(),
        issues: details.issues.clone(),
    }
}

/// Every check of Run for the selected setup and the connected machine: Run's check rules'
/// failures, check by check.
pub fn run_checklist(state: &AppState) -> RunChecklist {
    let rules = run_check_rules();
    let subject = RunCheckSubject { state };
    let failures = run_rules(&rules, [&subject], &RuleRun::default());
    let found: Vec<Finding<RunFix, CheckDetails>> =
        failures.iter().map(|failure| failure.finding()).collect();
    let checks: Vec<RunCheck> = CheckId::ALL.iter().map(|id| check_of(*id, &found)).collect();
    // What blocks Run: the first failure at error, as its rule says it.
    let blocker =
        failures.iter().find(|failure| failure.failure.severity == ReportedSeverity::Error).map(|failure| {
            let text = failure.explain();
            let reason = text.details.reason.unwrap_or_else(|| text.problem.into());
            Reason::About { name: failure.rule.label().to_owned(), reason: Box::new(reason) }
        });
    let program_check = dialect(state);
    let parts = match program_check.map(|check| &check.result) {
        Some(Slot::Ready(result)) => match result.as_ref() {
            PrepareResult::Prepared { program, .. } => program.info.parts.len().max(1),
            PrepareResult::Refused { .. } => 1,
        },
        _ => 1,
    };
    RunChecklist { ready: blocker.is_none(), checks, blocker, parts }
}

/// Whether every check has its background result for the state as it is: Run's rules were
/// evaluated for the current document, setup and machine, and the dialect check answered for the
/// selected plan and connection (or there is no program to check). Agents wait for it before
/// asking for Run.
pub fn checks_settled(state: &AppState) -> bool {
    let rules = state.job.checks.failures.as_ref().is_some_and(|(key, _)| key.same(&FailuresKey::of(state)));
    let Some(slot) = state.selected_toolpath() else { return rules };
    let Some(data) = slot.ready() else { return rules };
    if has_errors(slot.diagnostics()) || data.program.is_empty() {
        return rules;
    }
    let dialect = program_check(state, Some(data)).is_some_and(|check| !check.result.is_pending());
    rules && dialect
}

/// What Run's rules found, when they were found for the state as it is.
fn fresh_failures(state: &AppState) -> Option<&Arc<[ToolpathDiagnostic]>> {
    let (key, failures) = state.job.checks.failures.as_ref()?;
    key.same(&FailuresKey::of(state)).then_some(failures)
}

/// The selected program's dialect check, when it is for that program and connection.
fn program_check<'a>(state: &'a AppState, data: Option<&Arc<ToolpathData>>) -> Option<&'a ProgramCheck> {
    let data = data?;
    let connection = &state.machine.snapshot.connection.id;
    state.job.checks.program.as_ref().filter(|check| check.is_for(data.key, connection, start_line(state)))
}

/// Where the selected program starts, as the machine's firmware prepared it.
pub(super) fn prepared_start(state: &AppState) -> Option<ProgramStart> {
    let check = dialect(state)?;
    let Slot::Ready(result) = &check.result else { return None };
    match result.as_ref() {
        PrepareResult::Prepared { program, .. } => program.info.start,
        PrepareResult::Refused { .. } => None,
    }
}

/// The operation a diagnostic is about, as an item of the setup.
fn operation_of(plate: &SetupId, diagnostic: &ToolpathDiagnostic) -> Option<ItemRef> {
    let operation = match (&diagnostic.action, &diagnostic.subject) {
        (
            Some(DiagnosticAction::EditOperation { operation } | DiagnosticAction::ResolveRule { operation }),
            _,
        ) => operation,
        (_, DiagnosticSubject::Operation { operation }) => operation,
        _ => return None,
    };
    Some(ItemRef::Operation { setup: plate.clone(), operation: operation.clone() })
}

fn issue(diagnostic: &ToolpathDiagnostic) -> RunIssue {
    RunIssue {
        level: diagnostic.level,
        problem: diagnostic.message.clone(),
        suggestion: diagnostic.suggestion.clone(),
    }
}

/// Diagnostic fixes lead to Prepare, except machine actions, which run here.
fn fix_for(plate: &SetupId, diagnostic: &ToolpathDiagnostic) -> RunFix {
    match &diagnostic.action {
        Some(DiagnosticAction::AssignTool { .. }) => RunFix::AssignTool,
        Some(DiagnosticAction::ReadAnchors) => RunFix::ReadAnchors { setup: plate.clone() },
        Some(DiagnosticAction::ShowHeightMap) => RunFix::HeightMap,
        _ => match operation_of(plate, diagnostic) {
            Some(item) => RunFix::OpenOperation(item),
            None => RunFix::OpenPrepare,
        },
    }
}

fn has_errors<'a>(mut diagnostics: impl Iterator<Item = &'a ToolpathDiagnostic>) -> bool {
    diagnostics.any(|d| d.level == DiagnosticLevel::Error)
}

impl Core {
    /// Brings what the checklist keeps up to date with the state: Run's rules against the
    /// machine when what they read changed, and the dialect check of a newly ready program.
    /// Cheap when nothing it reads changed (no allocation); nothing here is sent to the machine.
    /// True when it changed what the checklist shows.
    pub(super) fn refresh_checks(&mut self) -> bool {
        if self.state.job.checks.seen.as_ref().is_some_and(|seen| seen.is_current(&self.state)) {
            return false;
        }
        self.state.job.checks.seen = Some(Seen::of(&self.state));
        let mut changed = false;
        let key = FailuresKey::of(&self.state);
        let stale = self.state.job.checks.failures.as_ref().is_none_or(|(known, _)| !known.same(&key));
        if stale {
            // The setup chain needs no machine; the rest waits for a connected one (`setup`).
            let failures = self.services.toolpaths.run_failures(
                &self.state.workspace.placed,
                key.plate.as_ref(),
                &self.state.machine.snapshot,
            );
            self.state.job.checks.failures = Some((key, Arc::from(failures)));
            changed = true;
        }
        let Some(slot) = self.state.selected_toolpath() else { return changed };
        let Some(data) = slot.ready().cloned() else { return changed };
        let errors = has_errors(slot.diagnostics());
        let connection = self.state.machine.snapshot.connection.id.clone();
        let start = start_line(&self.state);
        let known = self
            .state
            .job
            .checks
            .program
            .as_ref()
            .is_some_and(|check| check.is_for(data.key, &connection, start));
        if known || errors || data.program.is_empty() {
            return changed;
        }
        // A contact report belongs to one complete routine. Inside its operation
        // we cannot tell which contacts would be missing from a partial replay.
        if let Some(line) = start
            && let Some(span) = data.operations.iter().find(|span| {
                span.contacts && u64::from(span.first_line) < line && line <= u64::from(span.last_line)
            })
        {
            self.state.job.checks.program = Some(ProgramCheck {
                plan: data.key,
                connection,
                start,
                result: Slot::Failed(format!(
                    "Line {line} is inside a probing operation. Start at line {} or after line {}.",
                    span.first_line, span.last_line
                )),
            });
            return true;
        }
        self.state.job.checks.program = Some(ProgramCheck {
            plan: data.key,
            connection: connection.clone(),
            start,
            result: Slot::Pending,
        });
        let machine = self.services.machine.clone();
        let inbox = self.inbox.clone();
        let source = data.program.clone();
        let plan = data.key;
        self.spawn(async move {
            let result = machine.prepare(source, start).await;
            inbox
                .post(Event::Done(Box::new(move |core| core.prepared(plan, connection, start, result))))
                .await;
        });
        true
    }

    /// The dialect's answer for a program; dropped when the check it answers was replaced.
    fn prepared(
        &mut self,
        plan: PlanKey,
        connection: Option<String>,
        start: Option<u64>,
        result: Result<Arc<PrepareResult>, MachineError>,
    ) {
        let Some(check) =
            self.state.job.checks.program.as_mut().filter(|check| check.is_for(plan, &connection, start))
        else {
            return;
        };
        check.result = match result {
            Ok(result) => Slot::Ready(result),
            Err(error) => Slot::Failed(error.to_string()),
        };
    }
}
