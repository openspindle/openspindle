//! Stage failures as a setup's diagnostics.

use openspindle_rules::{Finding, ReportedSeverity, RuleFixes};

use crate::diagnostics::{Diagnostic, QuickFix, Severity, Subject};

use super::stages::{DiagnosticDetails, OperationStage};

/// What an operation rule offers where the operation's own settings resolve it: editing the operation.
pub fn edit_operation<'a>() -> RuleFixes<OperationStage<'a>> {
    RuleFixes {
        offer: |failure| vec![QuickFix::EditOperation { operation_id: failure.first.operation.id.clone() }],
        apply: None,
    }
}

/// A finding of a stage whose findings are diagnostics, as a setup's diagnostic: coded by its
/// rule's id, with the rule's problem as the message and its advice, about what the rule names
/// (else `about`), where on the bed, on the first line it locates, with the first fix it offers.
pub fn finding_diagnostic(finding: &Finding<QuickFix, DiagnosticDetails>, about: Subject) -> Diagnostic {
    let text = &finding.text;
    Diagnostic {
        severity: match finding.severity {
            ReportedSeverity::Error => Severity::Error,
            ReportedSeverity::Warning => Severity::Warning,
        },
        code: finding.rule.to_owned(),
        message: text.details.reason.clone().unwrap_or_else(|| text.problem.clone().into()),
        advice: text.advice.clone().filter(|advice| !advice.is_empty()),
        subject: text.details.about.clone().unwrap_or(about),
        places: text.details.places.clone(),
        lines: None,
        line: finding.lines.first().map(|lines| lines.start),
        fix: finding.fixes.first().cloned(),
    }
}
