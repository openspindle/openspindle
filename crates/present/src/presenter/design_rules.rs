//! Design rules (P19): what the selected setup's program breaks of the rules (the compiler's,
//! the setup's, the operations', the tools' and the design rules' alike), as the results card,
//! the Design rules dialog and the rules button's badge show it, and the Project settings
//! dialog, where a project sets them.

use openspindle_app::{AppState, Command, PrepareCmd, ShellCmd, Slot, ToolpathSlot};
use openspindle_nc::numbers::{grouped_decimal, number_text};
use openspindle_ports::{
    DiagnosticLevel, DiagnosticSubject, Outline, RuleOutline, RuleSetting, RuleSettings, RuleSeverity,
    RunCheckGroup, ToolpathDiagnostic,
};

use super::diagnostics::{fixes, show};
use super::reason_words::reason_text;
use super::{action, close};
use crate::IconId;
use crate::vm::Availability;
use crate::vm::{
    ActionVm, BadgeVm, DesignRuleResultsVm, DesignRulesVm, EmptyLook, EmptyVm, HeaderVm, IssueVm, ItemRowVm,
    MEASUREMENT_DECIMALS, MachineRulesVm, NumberFieldVm, RuleRowVm, RulesSave, SelectFieldVm, Severity,
    SubmitVm, WorkspaceSettingsVm,
};

/// What the card and the dialog are titled.
const TITLE: &str = "Design Rules";

/// The results card over the 3D view, while it shows and a setup is selected.
pub(super) fn results(state: &AppState) -> Option<DesignRuleResultsVm> {
    if !state.prepare.design_rules {
        return None;
    }
    check(state, action(state, crate::vm::CLOSE, hide()))
}

/// The Design rules dialog: the card's content, its Close closing the dialog.
pub(super) fn dialog(state: &AppState) -> DesignRulesVm {
    check(state, close(state)).unwrap_or_else(|| DesignRuleResultsVm {
        header: header(state, String::new()),
        close: close(state),
        summary: "There is no setup to check.".to_owned(),
        violations: Vec::new(),
        empty: None,
    })
}

fn check_command() -> Command {
    Command::Prepare(PrepareCmd::DesignRules(true))
}

fn hide() -> Command {
    Command::Prepare(PrepareCmd::DesignRules(false))
}

/// The results' header: "Design Rules" over `setup`, Check Again at its end.
fn header(state: &AppState, plate: String) -> HeaderVm {
    let check_again = action(state, "Check Again", check_command()).with_icon(IconId::RefreshCw);
    HeaderVm::new(TITLE).with_description(plate).with_action(check_again)
}

/// What the selected setup breaks of the design rules, as its program was last made; None
/// without a selected setup.
fn check(state: &AppState, close: ActionVm) -> Option<DesignRuleResultsVm> {
    let outline = &state.workspace.outline;
    let plate = outline.selected_setup()?;
    let header = header(state, plate.label.clone());
    let toolpath = state.toolpaths.get(&plate.id);
    match toolpath.map(|toolpath| &toolpath.slot) {
        Some(Slot::Ready(_)) => {}
        Some(Slot::Failed(reason)) => {
            return Some(DesignRuleResultsVm {
                header,
                close,
                summary: reason.clone(),
                violations: Vec::new(),
                empty: None,
            });
        }
        Some(Slot::Pending) | None => {
            return Some(DesignRuleResultsVm {
                header,
                close,
                summary: "Checking…".to_owned(),
                violations: Vec::new(),
                empty: None,
            });
        }
    }
    // The program's and its references'.
    let diagnostics = || toolpath.into_iter().flat_map(ToolpathSlot::diagnostics);
    let mut violations: Vec<(Severity, ItemRowVm)> = diagnostics()
        .enumerate()
        .map(|(n, d)| {
            let shown = !d.places.is_empty()
                || d.line.is_some()
                || matches!(d.subject, DiagnosticSubject::Operation { .. });
            let mut show = show(state, &plate.id, d);
            if !shown {
                show.availability = Availability::unavailable("It has no place in the 3D view.");
            }
            let severity = Severity::from(d.level);
            let mut issue =
                IssueVm::new(severity, reason_text(&d.message)).with_suggestion(d.suggestion.clone());
            for fix in fixes(state, &plate.id, d) {
                issue = issue.with_action(fix);
            }
            let row =
                ItemRowVm::new(format!("violation-{n}"), rule_label(outline, d.rule.as_deref(), d.check))
                    .with_action(show.with_icon(IconId::Eye))
                    .with_issues(vec![issue]);
            (severity, row)
        })
        .collect();
    // Errors first, each level in the order found.
    violations.sort_by_key(|(severity, _)| *severity != Severity::Error);
    // The violations are the list; only a setup with none says so.
    let empty = violations
        .is_empty()
        .then(|| EmptyVm::new("Nothing on this setup breaks a design rule.").with_look(EmptyLook::Inline));
    Some(DesignRuleResultsVm {
        header,
        close,
        summary: String::new(),
        empty,
        violations: violations.into_iter().map(|(_, row)| row).collect(),
    })
}

/// How many errors and warnings.
fn counts<'a>(diagnostics: impl Iterator<Item = &'a ToolpathDiagnostic>) -> (usize, usize) {
    diagnostics.fold((0, 0), |(errors, warnings), d| match d.level {
        DiagnosticLevel::Error => (errors + 1, warnings),
        DiagnosticLevel::Warning => (errors, warnings + 1),
    })
}

/// The rules button's badge: how many errors and warnings the selected setup's program has, in
/// the danger's colour with an error, else the warning's; None without any, or while it is made.
pub(super) fn badge(state: &AppState) -> Option<BadgeVm> {
    let (errors, warnings) = counts(state.selected_toolpath()?.diagnostics());
    let tone = match (errors, warnings) {
        (0, 0) => return None,
        (0, _) => Severity::Warning.tone(),
        _ => Severity::Error.tone(),
    };
    Some(BadgeVm::new((errors + warnings).to_string(), tone))
}

/// A rule's name as the outline lists it, its id for a rule it does not; without a rule (the
/// compiler's own), the Run check it counts under.
fn rule_label(outline: &Outline, rule: Option<&str>, check: RunCheckGroup) -> String {
    let Some(id) = rule else {
        return match check {
            RunCheckGroup::Program => "Program",
            RunCheckGroup::Tools => "Tools",
            RunCheckGroup::Operations => "Operations",
            RunCheckGroup::DesignRules => "Design Rules",
            RunCheckGroup::Machine => "Machine",
        }
        .to_owned();
    };
    outline
        .rules
        .iter()
        .find(|outline| outline.id == id)
        .map_or_else(|| id.to_owned(), |rule| rule.name.clone())
}

pub(super) fn workspace_settings_dialog(state: &AppState) -> WorkspaceSettingsVm {
    let outline = &state.workspace.outline;
    let shown: Vec<&RuleOutline> = outline.rules.iter().filter(|rule| rule.configurable).collect();
    let rules = shown.iter().filter(|rule| rule.machine.is_none()).map(|rule| row(state, rule)).collect();
    let mut machines: Vec<MachineRulesVm> = Vec::new();
    for rule in shown.iter().filter(|rule| rule.machine.is_some()) {
        let name = rule.machine.clone().unwrap_or_default();
        match machines.iter_mut().find(|machine| machine.name == name) {
            Some(machine) => machine.rules.push(row(state, rule)),
            None => machines.push(MachineRulesVm { name, rules: vec![row(state, rule)] }),
        }
    }
    let defaults = RuleSettings(
        shown
            .iter()
            .map(|rule| RuleSetting {
                rule: rule.id.clone(),
                severity: rule.severity,
                limit: rule.limit.as_ref().map(|limit| limit.default),
            })
            .collect(),
    );
    let close = close(state);
    let save = SubmitVm::new(
        "Save",
        openspindle_app::availability(
            state,
            &Command::Edit(openspindle_ports::Edit::RuleSettingsSet { settings: RuleSettings::default() }),
        )
        .into(),
        RulesSave { kept: outline.rule_settings.clone() },
    )
    .then(close.commands().cloned());
    WorkspaceSettingsVm {
        title: "Project Settings",
        page: "Design Rules",
        page_icon: IconId::ShieldCheck,
        rules,
        machines,
        settings: outline.rule_settings.clone(),
        defaults,
        reset: action(state, "Reset to Defaults", Command::Shell(ShellCmd::ResetRuleSeverities)),
        save,
        close,
    }
}

fn row(state: &AppState, rule: &RuleOutline) -> RuleRowVm {
    // The one chosen, else the project's, else the rule's own.
    let shown = state
        .shell
        .rule_severities
        .iter()
        .find(|(chosen, _)| *chosen == rule.id)
        .map(|(_, severity)| *severity)
        .or_else(|| {
            let set = state.workspace.outline.rule_settings.0.iter().find(|set| set.rule == rule.id);
            set.map(|set| set.severity)
        })
        .unwrap_or(rule.severity);
    let choice = |severity: RuleSeverity, label: &str| {
        let choose = Command::Shell(ShellCmd::RuleSeverity { rule: rule.id.clone(), severity });
        (severity == shown, action(state, label, choose))
    };
    RuleRowVm {
        id: rule.id.clone(),
        label: rule.name.clone(),
        description: rule.description.clone(),
        severity: SelectFieldVm::marked(
            "Severity",
            vec![
                choice(RuleSeverity::Error, "Error"),
                choice(RuleSeverity::Warning, "Warning"),
                choice(RuleSeverity::Ignore, "Ignore"),
            ],
        ),
        shown,
        limit: rule.limit.as_ref().map(|limit| {
            let unit = limit.unit.clone().unwrap_or_default();
            let min = limit.min.unwrap_or(f64::NEG_INFINITY);
            let max = limit.max.unwrap_or(f64::INFINITY);
            let range = format!(
                "{} must be from {} to {} {unit}.",
                rule.name,
                number_text(min),
                grouped_decimal(max)
            );
            // Millimetres show three decimals; other units as they are.
            let decimals = (unit == "mm").then_some(MEASUREMENT_DECIMALS);
            NumberFieldVm::typed(rule.name.clone(), None)
                .with_key(rule.id.clone())
                .with_unit(Some(unit))
                .with_range(Some((min, max)))
                .with_decimals(decimals)
                .with_problems(range, format!("{} is required.", rule.name))
        }),
    }
}
