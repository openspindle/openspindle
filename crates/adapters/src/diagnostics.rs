//! A setup's diagnostics as the ports' `ToolpathDiagnostic`s: what compiling reports, what the
//! operation and tool rules find, and what the setup breaks of the
//! project's design rules, each with what it is
//! about, where it is, the Run check that counts it and what fixes it; and, apart from those,
//! what the reference rules find, which read the project's part the program leaves out.
//!
//! Every rule is the domain's, in its one list, tested by its one runner (`run_rules`), and the
//! design rules by the domain's check (`check_design_rules`); this file only picks the subjects
//! the operation, reference and tool stages test and maps what they return for the views.

use openspindle_domain::compile::compile::{CompiledSetup, program_lines_of};
use openspindle_domain::design_rules::check::{check_design_rules, operation_start};
use openspindle_domain::design_rules::program_rules::resolved_file_source;
use openspindle_domain::diagnostics::{
    Diagnostic, Place, QuickFix as DomainFix, SETUP_SUBJECT, Severity, Subject, operation_subject,
    tool_subject,
};
use openspindle_domain::machines::catalog::definition_for_setup;
use openspindle_domain::models::composition::{NodeId, PositionBasis};
use openspindle_domain::operations::operation::OperationSource;
use openspindle_domain::rules::diagnostics::finding_diagnostic;
use openspindle_domain::rules::rules::rules_of;
use openspindle_domain::rules::stages::{
    OperationRuleSubject, OperationStage, ReferenceRuleSubject, ReferenceStage, SetupStage, ToolStage,
    setup_subjects,
};
use openspindle_domain::setup::active::active_setup;
use openspindle_domain::setup::setup::Setup;
use openspindle_domain::setup::uses::OccurrenceEdit;
use openspindle_domain::tools::tool::Tool;
use openspindle_domain::tools::tool_table::tool_rule_subjects;
use openspindle_domain::workspace::workspace::WorkspaceState;
use openspindle_ports::{
    DiagnosticAction, DiagnosticLevel, DiagnosticPlace, DiagnosticSubject, Edit, OperationId, QuickFix,
    RunCheckGroup, SetupId, ToolpathDiagnostic,
};
use openspindle_rules::{RuleLines, RuleRun, RuleSettings, run_rules};

/// What the views call a fix that changes an operation's NC.
const APPLY: &str = "Apply";

/// What a setup's program brings to its diagnostics list, Run's checks and the design rule
/// results, in that order: the compiler's, the operations' and the tool table's, then the design
/// rules' violations (errors first, then by operation and rule). `setup` is as compiling reads it
/// (`compiled_view`); the references' come apart (`reference_diagnostics`).
pub(crate) fn setup_diagnostics(
    plate: &Setup,
    compiled: &CompiledSetup,
    state: &WorkspaceState,
) -> Vec<ToolpathDiagnostic> {
    let machined = active_setup(plate);
    let kit = definition_for_setup(plate);
    // On a machine no machine definition has, its operations are not tested: compiling says why there is no
    // program.
    let operations: Vec<OperationRuleSubject<'_>> = match kit {
        Some(kit) => machined
            .operations
            .iter()
            .map(|operation| OperationRuleSubject { operation, setup: &machined, definition: kit, compiled })
            .collect(),
        None => Vec::new(),
    };
    let operation_rules = rules_of::<OperationStage<'_>>(kit);
    let tools = tool_rule_subjects(&machined, &state.tools);
    let tool_rules = rules_of::<ToolStage<'_>>(kit);
    let setup = setup_subjects(plate);
    let setup_rules = rules_of::<SetupStage<'_>>(kit);

    // Each with every fix its rule offers, of which the diagnostic keeps the first.
    let mut found: Vec<(Diagnostic, Vec<DomainFix>)> =
        compiled.diagnostics.iter().map(|diagnostic| (diagnostic.clone(), Vec::new())).collect();
    // The rules' own, which name their rule, come after the compiler's.
    let compiler = found.len();
    found.extend(run_rules(&setup_rules, &setup, &RuleRun::default()).iter().map(|failure| {
        let finding = failure.finding();
        (finding_diagnostic(&finding, SETUP_SUBJECT), finding.fixes)
    }));
    found.extend(run_rules(&operation_rules, &operations, &RuleRun::default()).iter().map(|failure| {
        let finding = failure.finding();
        (finding_diagnostic(&finding, operation_subject(&failure.failure.first.operation.id)), finding.fixes)
    }));
    found.extend(run_rules(&tool_rules, &tools, &RuleRun::default()).iter().map(|failure| {
        (finding_diagnostic(&failure.finding(), tool_subject(failure.failure.first.entry.number)), Vec::new())
    }));
    let mut out: Vec<ToolpathDiagnostic> = found
        .iter()
        .enumerate()
        .map(|(index, (diagnostic, offered))| {
            let mut out = setup_diagnostic(plate, diagnostic, &program_lines_of(compiled, diagnostic));
            out.fixes = offered.iter().filter_map(|fix| edit_fix(&machined, fix)).collect();
            if index >= compiler {
                out.rule = Some(diagnostic.code.clone());
            }
            out
        })
        .collect();
    out.extend(
        design_rule_violations(&machined, compiled, &state.rule_settings, &state.tools)
            .into_iter()
            .map(|(violation, fix)| design_diagnostic(plate, violation, fix)),
    );
    out
}

/// What the reference rules find of the setup's operations: what its plan key leaves out, so
/// worked out apart from its program, on every change. They concern no program lines.
pub(crate) fn reference_diagnostics(plate: &Setup) -> Vec<ToolpathDiagnostic> {
    let machined = active_setup(plate);
    let kit = definition_for_setup(plate);
    let subjects: Vec<ReferenceRuleSubject<'_>> = machined
        .operations
        .iter()
        .map(|operation| ReferenceRuleSubject { operation, setup: &machined })
        .collect();
    let rules = rules_of::<ReferenceStage<'_>>(kit);
    run_rules(&rules, &subjects, &RuleRun::default())
        .iter()
        .map(|failure| {
            let finding = failure.finding();
            let offered = &finding.fixes;
            let diagnostic =
                finding_diagnostic(&finding, operation_subject(&failure.failure.first.operation.id));
            let mut out = setup_diagnostic(plate, &diagnostic, &[]);
            out.fixes = offered.iter().filter_map(|fix| edit_fix(&machined, fix)).collect();
            out.rule = Some(diagnostic.code);
            out
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------
// The ports' diagnostics

/// A setup diagnostic: counted by its fix, at
/// the program lines it concerns (`lines`).
fn setup_diagnostic(plate: &Setup, diagnostic: &Diagnostic, lines: &[RuleLines]) -> ToolpathDiagnostic {
    let check = match &diagnostic.fix {
        Some(DomainFix::AssignTool { .. }) => RunCheckGroup::Tools,
        Some(DomainFix::ConfirmDatum) => RunCheckGroup::Operations,
        _ if diagnostic.code.starts_with("tool-") => RunCheckGroup::Tools,
        Some(DomainFix::EditOperation { .. }) => RunCheckGroup::Operations,
        _ => RunCheckGroup::Program,
    };
    ToolpathDiagnostic {
        level: level(diagnostic.severity),
        message: diagnostic.message.clone(),
        line: first_line(lines),
        rule: None,
        subject: subject(&diagnostic.subject),
        places: places(plate, diagnostic.places.as_deref(), lines),
        fixes: Vec::new(),
        check,
        action: diagnostic.fix.as_ref().and_then(action),
        suggestion: diagnostic.advice.clone(),
    }
}

/// A fix the diagnostic carries as the edit it makes: "I set it up on the machine" confirms the
/// field, "Mark as reviewed" dismisses a notice. None for other
/// fixes.
fn edit_fix(plate: &Setup, fix: &DomainFix) -> Option<QuickFix> {
    let plate_id = SetupId::new(plate.id.clone());
    match fix {
        DomainFix::DismissNotice { notice_id } => Some(QuickFix {
            label: "Mark as reviewed".to_owned(),
            edit: Edit::SetupDismissNotice { setup: plate_id, notice: notice_id.clone() },
        }),
        DomainFix::FixtureFromProgram { fixture } => {
            let relation = plate.assembly.find(&NodeId::new(fixture))?.imported.clone()?;
            let edit = OccurrenceEdit::Mount { id: NodeId::new(fixture), relation };
            Some(QuickFix {
                label: "Put it back where its program has it".to_owned(),
                edit: Edit::Occurrence { setup: plate_id, edit: Box::new(edit), model: None },
            })
        }
        DomainFix::ConfirmDatum => {
            let at = crate::workspace::now_ms();
            let edit = OccurrenceEdit::Certainty {
                id: plate.assembly.wcs.clone()?,
                certainty: PositionBasis::Measured { measured_at: at },
            };
            Some(QuickFix {
                label: "I set it up on the machine".to_owned(),
                edit: Edit::Occurrence { setup: plate_id, edit: Box::new(edit), model: None },
            })
        }
        _ => None,
    }
}

/// A design rule violation, with the change its rule suggests made for an NC file's operation.
fn design_diagnostic(plate: &Setup, violation: Diagnostic, fix: Option<QuickFix>) -> ToolpathDiagnostic {
    let lines = violation.lines.clone().unwrap_or_default();
    ToolpathDiagnostic {
        level: level(violation.severity),
        message: violation.message.clone(),
        line: first_line(&lines),
        rule: Some(violation.code.clone()),
        subject: subject(&violation.subject),
        places: places(plate, violation.places.as_deref(), &lines),
        fixes: fix.into_iter().collect(),
        check: RunCheckGroup::DesignRules,
        action: violation.fix.as_ref().and_then(action),
        suggestion: violation.advice.clone(),
    }
}

fn level(severity: Severity) -> DiagnosticLevel {
    match severity {
        Severity::Error => DiagnosticLevel::Error,
        Severity::Warning => DiagnosticLevel::Warning,
    }
}

fn line_number(value: u64) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

fn first_line(lines: &[RuleLines]) -> Option<u32> {
    lines.iter().map(|lines| lines.start).min().map(line_number)
}

fn subject(subject: &Subject) -> DiagnosticSubject {
    match subject {
        Subject::Setup => DiagnosticSubject::Setup,
        Subject::Assembly { .. } => DiagnosticSubject::Assembly,
        Subject::Operation { operation_id } => {
            DiagnosticSubject::Operation { operation: OperationId::new(operation_id.clone()) }
        }
        // The implicit tool's entry has no number; its diagnostics are the setup's.
        Subject::Tool { number: Some(number) } => DiagnosticSubject::Tool { number: *number },
        Subject::Tool { number: None } => DiagnosticSubject::Setup,
    }
}

/// Where a fix is made, as the Run checklist offers it; None for a reference field's fixes and a
/// notice's, which the diagnostic carries as edits (`edit_fix`).
fn action(fix: &DomainFix) -> Option<DiagnosticAction> {
    Some(match fix {
        DomainFix::ConfirmDatum | DomainFix::DismissNotice { .. } | DomainFix::FixtureFromProgram { .. } => {
            return None;
        }
        DomainFix::AssignTool { tool_number } => DiagnosticAction::AssignTool { number: *tool_number },
        DomainFix::ReadAnchors => DiagnosticAction::ReadAnchors,
        DomainFix::ShowHeightMap => DiagnosticAction::ShowHeightMap,
        DomainFix::EditOperation { operation_id } => {
            DiagnosticAction::EditOperation { operation: OperationId::new(operation_id.clone()) }
        }
        DomainFix::ResolveRule { operation_id, .. } => {
            DiagnosticAction::ResolveRule { operation: OperationId::new(operation_id.clone()) }
        }
    })
}

/// Where the 3D view marks a diagnostic, in work coordinates: its places' anchors (a point, a
/// path's middle point, the middle of an area's top), each at its lines.
fn places(plate: &Setup, places: Option<&[Place]>, lines: &[RuleLines]) -> Vec<DiagnosticPlace> {
    let Some(places) = places.filter(|places| !places.is_empty()) else { return Vec::new() };
    let Ok(origin) = plate.work_origin() else { return Vec::new() };
    let lines: Vec<(u32, u32)> =
        lines.iter().map(|lines| (line_number(lines.start), line_number(lines.end))).collect();
    places
        .iter()
        .filter_map(|place| {
            let at = match place {
                Place::Point { at } => *at,
                Place::Path { points } => *points.get(points.len() / 2)?,
                Place::Area { min, max } => {
                    [(min[0] + max[0]) / 2.0, (min[1] + max[1]) / 2.0, min[2].max(max[2])]
                }
            };
            Some(DiagnosticPlace {
                point: [at[0] - origin[0], at[1] - origin[1], at[2] - origin[2]],
                lines: lines.clone(),
            })
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------
// The design rules

/// What a setup breaks of the move rules and its machine's program rules, as the project's
/// settings report them (the domain's `check_design_rules`), errors first, then by operation and
/// rule; each with the change its rule suggests made, for an NC file's operation. `setup` is the
/// setup as it machines (`active_setup`). What the check notes as not checked is not carried.
fn design_rule_violations(
    plate: &Setup,
    compiled: &CompiledSetup,
    settings: &RuleSettings,
    library: &[Tool],
) -> Vec<(Diagnostic, Option<QuickFix>)> {
    let check = check_design_rules(plate, compiled, settings, library);
    for note in &check.notes {
        log::debug!("setup {}: {note}", plate.id);
    }
    check
        .violations
        .into_iter()
        .map(|violation| {
            let fix = violation.fix.as_ref().and_then(|fix| resolved_fix(plate, fix));
            (violation, fix)
        })
        .collect()
}

/// The operation's source with a rule resolved as its fix says, as the Apply the views offer;
/// None for a fix of another kind, an operation that is not an NC file's, or NC it leaves as it
/// is.
fn resolved_fix(plate: &Setup, fix: &DomainFix) -> Option<QuickFix> {
    let DomainFix::ResolveRule { operation_id, rule, resolution } = fix else { return None };
    let operation = plate.operations.iter().find(|operation| operation.id == *operation_id)?;
    let kit = definition_for_setup(plate)?;
    let start = operation_start(plate, operation_id, Some(kit));
    let source = resolved_file_source(operation, kit, rule, *resolution, &start)?;
    Some(QuickFix {
        label: APPLY.to_owned(),
        edit: Edit::OperationSource {
            setup: SetupId::new(plate.id.clone()),
            operation: OperationId::new(operation.id.clone()),
            source: Box::new(OperationSource::File(source)),
            expected_revision: Some(operation.revision),
        },
    })
}
