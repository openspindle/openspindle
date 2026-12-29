//! Why an operation's NC, or a setup's program, is not generated (`Unplannable`), and the rules
//! of the generation stage, one for each reason, which report it as every rule's failure is.

use openspindle_nc::block::NcBlockProblem;
use openspindle_reasons::Reason;
use openspindle_rules::{RuleFixes, RuleText, run_rules};

use crate::diagnostics::{Diagnostic, QuickFix, SETUP_SUBJECT, Subject, operation_subject};
use crate::machines::catalog::NO_DEFINITION;
use crate::machines::definition::MachineDefinition;
use crate::operations::operation::{
    OPERATION_LIMITS, Operation, OperationSource, ProbingSource, ProbingTask,
};
use crate::primitives::plural;
use crate::rules::diagnostics::finding_diagnostic;
use crate::rules::rules::rules_of;
use crate::rules::stages::{DiagnosticDetails, GenerationStage, GenerationSubject, StageRule};
use crate::setup::setup::Setup;
use openspindle_nc::gcode::MAX_PROGRAM_LINES;

/// How a probing operation's machine falls short of its strategy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProbingSupport {
    /// The machine does not probe.
    NoProbing,
    /// It probes, but has no method for the strategy.
    Strategy,
}

/// Where a probing operation's probe is set: in the operation, or in an entry of the setup's
/// tool table (by its number; None for the implicit tool's).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProbeAt {
    Operation,
    Entry(Option<i64>),
}

/// Why NC is not generated: for an operation, which then contributes none, or for the setup's
/// whole program, which is then empty. Its rule in the generation stage says it.
#[derive(Debug, Clone, PartialEq)]
pub enum Unplannable {
    /// The setup is on a machine no machine definition has: nothing says how its machine reads NC.
    MachineUnknown,
    /// A kind's resolve was handed an operation of another kind.
    NotOfKind { operation_id: String },
    /// A PCB operation whose toolpath is not generated yet.
    Pending { operation_id: String },
    /// A probing operation on a machine (`machine`, its name) that cannot perform its strategy.
    ProbingUnsupported { operation_id: String, machine: &'static str, support: ProbingSupport },
    /// A probing operation without a probe its method runs with, or with one it refuses, as
    /// `reason` says; `at` is where the probe is set.
    ProbingProbe { operation_id: String, reason: String, at: ProbeAt },
    /// A probing operation whose method did not generate its NC: its first issue as the method
    /// words it; None where it gives none.
    ProbingInvalid { operation_id: String, reason: Option<Reason> },
    /// An operation whose NC cannot be combined safely: at `line` of its own NC, as `problem` says.
    OperationUnsafe { operation_id: String, line: usize, problem: String },
    /// The combined program is larger than the machine takes.
    ProgramTooLarge,
    /// A line of the program that cannot run as written, which the preview leaves out: of an
    /// operation (`line` of its own NC) or of the program, and how many more cannot either.
    NcUnreadable { operation_id: Option<String>, line: usize, problem: NcBlockProblem, more: usize },
}

impl Unplannable {
    /// The operation it is about; None for the setup's program.
    fn operation_id(&self) -> Option<&str> {
        match self {
            Self::MachineUnknown | Self::ProgramTooLarge => None,
            Self::NcUnreadable { operation_id, .. } => operation_id.as_deref(),
            Self::NotOfKind { operation_id }
            | Self::Pending { operation_id }
            | Self::ProbingUnsupported { operation_id, .. }
            | Self::ProbingProbe { operation_id, .. }
            | Self::ProbingInvalid { operation_id, .. }
            | Self::OperationUnsafe { operation_id, .. } => Some(operation_id),
        }
    }
}

/// The operation a refusal is about, on the subject's setup.
fn operation<'a>(subject: &GenerationSubject<'a>) -> Option<&'a Operation> {
    let id = subject.unplannable.operation_id()?;
    subject.setup.operations.iter().find(|operation| operation.id == id)
}

/// The name of the operation a refusal is about, as its message starts.
fn name(subject: &GenerationSubject<'_>) -> String {
    operation(subject).map(|operation| operation.name.clone()).unwrap_or_default()
}

/// What a refusal is about: its operation, else the setup.
fn about(subject: &GenerationSubject<'_>) -> Subject {
    subject.unplannable.operation_id().map_or(SETUP_SUBJECT, operation_subject)
}

/// A refusal's words, about what it is about.
fn said(subject: &GenerationSubject<'_>, problem: String) -> RuleText<DiagnosticDetails> {
    RuleText {
        problem,
        advice: None,
        worst: None,
        details: DiagnosticDetails { about: Some(about(subject)), places: None, reason: None },
    }
}

/// A refusal's typed reason, about what it is about: the views word it.
fn typed(subject: &GenerationSubject<'_>, reason: Reason) -> RuleText<DiagnosticDetails> {
    RuleText {
        details: DiagnosticDetails { reason: Some(reason), ..said(subject, String::new()).details },
        ..said(subject, String::new())
    }
}

/// The line a refusal is on: of the operation's own NC, else of the program.
fn line(subject: &GenerationSubject<'_>) -> Vec<u64> {
    match subject.unplannable {
        Unplannable::OperationUnsafe { line, .. } | Unplannable::NcUnreadable { line, .. } => {
            vec![*line as u64]
        }
        _ => Vec::new(),
    }
}

/// The probing source of the operation a refusal is about.
fn probing(subject: &GenerationSubject<'_>) -> Option<ProbingSource> {
    match &operation(subject)?.source {
        OperationSource::Probing(source) => Some(source.clone()),
        _ => None,
    }
}

/// Why a task's NC was not generated, where its method gives no reason.
fn invalid(task: ProbingTask) -> &'static str {
    match task {
        ProbingTask::Grid => "the probe grid is invalid.",
        ProbingTask::SingleSurface => "the single surface probing is invalid.",
        ProbingTask::Outline => "the trace is invalid.",
        ProbingTask::Origin => "the probing is invalid.",
        ProbingTask::Inspection => "the inspection is invalid.",
    }
}

/// 1234567 as "1,234,567".
fn grouped(value: usize) -> String {
    let digits = value.to_string();
    let mut text = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

/// Editing the operation the refusal is about.
fn edit_operation<'a>() -> RuleFixes<GenerationStage<'a>> {
    RuleFixes {
        offer: |failure| {
            failure
                .first
                .unplannable
                .operation_id()
                .map(|id| QuickFix::EditOperation { operation_id: id.to_owned() })
                .into_iter()
                .collect()
        },
        apply: None,
    }
}

/// The generation stage's rules: one for each reason NC is not generated, each an error.
pub fn generation_rules<'a>() -> Vec<StageRule<GenerationStage<'a>>> {
    vec![
        StageRule::<GenerationStage>::error(
            "machine-unknown",
            "Machine Known",
            "A setup's machine is one OpenSpindle knows, so it knows how the machine reads NC.",
            |subject, _| !matches!(subject.unplannable, Unplannable::MachineUnknown),
            |failure| said(failure.first, NO_DEFINITION.to_owned()),
        ),
        StageRule::<GenerationStage>::error(
            "operation-unsupported",
            "Operation of Its Kind",
            "An operation is resolved by its own kind.",
            |subject, _| !matches!(subject.unplannable, Unplannable::NotOfKind { .. }),
            |failure| {
                let name = name(failure.first);
                said(failure.first, format!("\"{name}\" is not an operation of this kind."))
            },
        ),
        StageRule::<GenerationStage>::error(
            "operation-pending",
            "Toolpath Generated",
            "A PCB operation runs once its toolpath is generated.",
            |subject, _| !matches!(subject.unplannable, Unplannable::Pending { .. }),
            |failure| {
                let name = name(failure.first);
                said(failure.first, format!("Generate the toolpath for \"{name}\" before running it."))
            },
        )
        .fixes(edit_operation()),
        StageRule::<GenerationStage>::error(
            "probing-unsupported",
            "Probing Supported",
            "A probing operation runs on a machine that probes, with a method for its strategy.",
            |subject, _| !matches!(subject.unplannable, Unplannable::ProbingUnsupported { .. }),
            |failure| {
                let subject = failure.first;
                let Unplannable::ProbingUnsupported { machine, support, .. } = subject.unplannable else {
                    return said(subject, String::new());
                };
                let name = name(subject);
                let label =
                    probing(subject).map(|source| source.strategy().label().to_string()).unwrap_or_default();
                let problem = match support {
                    ProbingSupport::Strategy => format!("{name}: the {machine} does not support {label}."),
                    ProbingSupport::NoProbing => format!("{name}: the {machine} does not probe."),
                };
                said(subject, problem)
            },
        ),
        StageRule::<GenerationStage>::error(
            "probing-probe",
            "Probe Set",
            "A probing operation runs with a probe its method runs with, in the setup's tool table.",
            |subject, _| !matches!(subject.unplannable, Unplannable::ProbingProbe { .. }),
            |failure| {
                let subject = failure.first;
                let Unplannable::ProbingProbe { reason, .. } = subject.unplannable else {
                    return said(subject, String::new());
                };
                said(subject, format!("{}: {reason}", name(subject)))
            },
        )
        .fixes(RuleFixes {
            offer: |failure| match failure.first.unplannable {
                Unplannable::ProbingProbe { at: ProbeAt::Entry(number), .. } => {
                    vec![QuickFix::AssignTool { tool_number: *number }]
                }
                Unplannable::ProbingProbe { operation_id, at: ProbeAt::Operation, .. } => {
                    vec![QuickFix::EditOperation { operation_id: operation_id.clone() }]
                }
                _ => Vec::new(),
            },
            apply: None,
        }),
        StageRule::<GenerationStage>::error(
            "probing-invalid",
            "Probing Generated",
            "A probing operation's method generates its NC from its settings.",
            |subject, _| !matches!(subject.unplannable, Unplannable::ProbingInvalid { .. }),
            |failure| {
                let subject = failure.first;
                let Unplannable::ProbingInvalid { reason, .. } = subject.unplannable else {
                    return said(subject, String::new());
                };
                let reason = match reason {
                    Some(reason) => reason.clone(),
                    None => probing(subject).map(|source| invalid(source.task())).unwrap_or_default().into(),
                };
                typed(subject, Reason::About { name: name(subject), reason: Box::new(reason) })
            },
        )
        .fixes(edit_operation()),
        StageRule::<GenerationStage>::error(
            "operation-unsafe",
            "Operation Combines Safely",
            "An operation's NC is combined with the others' only where it can be safely.",
            |subject, _| !matches!(subject.unplannable, Unplannable::OperationUnsafe { .. }),
            |failure| {
                let subject = failure.first;
                let Unplannable::OperationUnsafe { line, problem, .. } = subject.unplannable else {
                    return said(subject, String::new());
                };
                said(subject, format!("{}, line {line}: {problem}", name(subject)))
            },
        )
        .locate(line),
        StageRule::<GenerationStage>::error(
            "program-too-large",
            "Program Size",
            "The combined program is no larger than an NC operation may be, which it imports again as.",
            |subject, _| !matches!(subject.unplannable, Unplannable::ProgramTooLarge),
            |failure| {
                let problem = format!(
                    "The combined program exceeds {} MiB or {} lines.",
                    OPERATION_LIMITS.nc_bytes / (1024 * 1024),
                    grouped(MAX_PROGRAM_LINES)
                );
                said(failure.first, problem)
            },
        ),
        StageRule::<GenerationStage>::error(
            "nc-unreadable",
            "NC Readable",
            "Every line of the program can run as written; the preview leaves out those that cannot.",
            |subject, _| !matches!(subject.unplannable, Unplannable::NcUnreadable { .. }),
            |failure| {
                let subject = failure.first;
                let Unplannable::NcUnreadable { line, problem, more, .. } = subject.unplannable else {
                    return said(subject, String::new());
                };
                let place = match operation(subject) {
                    Some(operation) => format!("{}, line", operation.name),
                    None => "Line".to_owned(),
                };
                let more = if *more > 0 {
                    format!("; {} cannot either", plural(*more, "more line"))
                } else {
                    String::new()
                };
                let problem = format!(
                    "{place} {line} {}, so the machine cannot run it as written{more}.",
                    problem.text()
                );
                said(subject, problem)
            },
        )
        .locate(line),
    ]
}

/// What `refusals` of `setup`'s NC say, as the generation stage's rules report them.
pub fn refusal_diagnostics(
    plate: &Setup,
    kit: Option<&MachineDefinition>,
    refusals: &[Unplannable],
) -> Vec<Diagnostic> {
    let subjects: Vec<GenerationSubject<'_>> =
        refusals.iter().map(|unplannable| GenerationSubject { setup: plate, unplannable }).collect();
    let rules = rules_of::<GenerationStage>(kit);
    run_rules(&rules, &subjects, &Default::default())
        .iter()
        .map(|failure| finding_diagnostic(&failure.finding(), SETUP_SUBJECT))
        .collect()
}
