//! What Run's rules find of a setup against the connected machine, for the run checklist.

use openspindle_domain::diagnostics::{
    Diagnostic, QuickFix, SETUP_SUBJECT, Severity, Subject, operation_subject,
};
use openspindle_domain::machines::catalog::definition_for_setup;
use openspindle_domain::rules::diagnostics::finding_diagnostic;
use openspindle_domain::rules::rules::rules_of;
use openspindle_domain::rules::stages::{ConnectedMachine, RunStage, run_subjects};
use openspindle_domain::setup::active::active_setup;
use openspindle_domain::setup::run_rules::SETUP_CHAIN;
use openspindle_ports as ports;
use openspindle_rules::{RuleRun, run_rules};

/// What Run's rules find of the setup (None: no setup) against the connected machine: its anchors, the height map it applies and its work origin,
/// as diagnostics, the setup chain's (a setup, with operations) under Program and the rest under
/// Machine. Nothing for a document of another engine.
pub fn run_failures(
    doc: &ports::WorkspaceDoc,
    plate: Option<&ports::SetupId>,
    machine: &ports::MachineSnapshot,
) -> Vec<ports::ToolpathDiagnostic> {
    let Some(doc) = crate::workspace::domain_doc(doc) else { return Vec::new() };
    let found = plate.and_then(|id| doc.state.setups.iter().find(|candidate| candidate.id == id.0));
    if plate.is_some() && found.is_none() {
        return Vec::new();
    }
    let active = found.map(|plate| active_setup(plate));
    let telemetry = machine.telemetry.as_ref();
    let connected = ConnectedMachine {
        connected_device_id: machine
            .connection
            .device
            .as_ref()
            .map(openspindle_machine_contract::snapshot::ConnectedDevice::machine_id),
        anchors: machine.anchors.value.clone(),
        compensation: telemetry.and_then(|telemetry| telemetry.compensation),
    };
    let subjects = run_subjects(active.as_deref(), &connected);
    let rules = rules_of::<RunStage>(active.as_deref().and_then(definition_for_setup));
    run_rules(&rules, subjects.iter(), &RuleRun::default())
        .iter()
        .map(|failure| {
            let about = match failure.failure.first.operation {
                Some(operation) => operation_subject(&operation.id),
                None => SETUP_SUBJECT,
            };
            let check = match failure.rule.rule_chain() {
                Some(SETUP_CHAIN) => ports::RunCheckGroup::Program,
                _ => ports::RunCheckGroup::Machine,
            };
            run_diagnostic(&finding_diagnostic(&failure.finding(), about), check)
        })
        .collect()
}

/// A run failure's diagnostic in the ports' terms.
fn run_diagnostic(diagnostic: &Diagnostic, check: ports::RunCheckGroup) -> ports::ToolpathDiagnostic {
    let level = match diagnostic.severity {
        Severity::Error => ports::DiagnosticLevel::Error,
        Severity::Warning => ports::DiagnosticLevel::Warning,
    };
    let subject = match &diagnostic.subject {
        Subject::Setup | Subject::Tool { number: None } => ports::DiagnosticSubject::Setup,
        Subject::Assembly { .. } => ports::DiagnosticSubject::Assembly,
        Subject::Operation { operation_id } => {
            ports::DiagnosticSubject::Operation { operation: ports::OperationId::new(operation_id.clone()) }
        }
        Subject::Tool { number: Some(number) } => ports::DiagnosticSubject::Tool { number: *number },
    };
    let action = diagnostic.fix.as_ref().and_then(|fix| match fix {
        QuickFix::ConfirmDatum | QuickFix::DismissNotice { .. } | QuickFix::FixtureFromProgram { .. } => None,
        QuickFix::AssignTool { tool_number } => {
            Some(ports::DiagnosticAction::AssignTool { number: *tool_number })
        }
        QuickFix::ReadAnchors => Some(ports::DiagnosticAction::ReadAnchors),
        QuickFix::ShowHeightMap => Some(ports::DiagnosticAction::ShowHeightMap),
        QuickFix::EditOperation { operation_id } => Some(ports::DiagnosticAction::EditOperation {
            operation: ports::OperationId::new(operation_id.clone()),
        }),
        QuickFix::ResolveRule { operation_id, .. } => Some(ports::DiagnosticAction::ResolveRule {
            operation: ports::OperationId::new(operation_id.clone()),
        }),
    });
    let mut out = ports::ToolpathDiagnostic::new(level, diagnostic.message.clone(), None);
    out.subject = subject;
    out.check = check;
    out.action = action;
    out.suggestion = diagnostic.advice.clone();
    out
}
