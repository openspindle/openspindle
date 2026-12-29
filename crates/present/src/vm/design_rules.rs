//! The design rules' view models (P19): the results of checking a setup against them (the card
//! over the 3D view, and the Design rules dialog), and the Project settings dialog, where a
//! project sets how each rule is reported and its limit.

use super::{ActionVm, EmptyVm, HeaderVm, ItemRowVm, NumberFieldVm, SelectFieldVm, Submit, SubmitVm};
use crate::icon::IconId;
use openspindle_app::Command;
use openspindle_ports::{Edit, RuleSetting, RuleSettings, RuleSeverity};

/// What the selected setup breaks of the project's design rules.
#[derive(Clone, Debug, PartialEq)]
pub struct DesignRuleResultsVm {
    /// "Design Rules" over the setup's label, with Check Again at its end.
    pub header: HeaderVm,
    /// "Close": hides the card (its header ends with it), or closes the dialog (the host draws it).
    pub close: ActionVm,
    /// Why there is nothing to list: "Checking…" while it is worked out, or what went wrong.
    pub summary: String,
    /// Each broken rule per subject, errors first: the rule's name over its problem with its
    /// fixes, and Show at its end.
    pub violations: Vec<ItemRowVm>,
    /// What the card says when nothing breaks a rule.
    pub empty: Option<EmptyVm>,
}

/// The Design rules dialog: the results card's content.
pub type DesignRulesVm = DesignRuleResultsVm;

/// The Project settings dialog: its page list, then the Design
/// rules page, where every rule a project sets has its severity and, for a rule with one, its
/// limit; Reset to defaults fills in the rules' own, and Save sets them.
#[derive(Clone, Debug, PartialEq)]
pub struct WorkspaceSettingsVm {
    /// "Project Settings".
    pub title: &'static str,
    /// The page the sidebar lists, and its heading: "Design Rules", and its icon.
    pub page: &'static str,
    pub page_icon: IconId,
    /// The rules of every machine, in the rules' order.
    pub rules: Vec<RuleRowVm>,
    /// Each machine's own rules, under its name.
    pub machines: Vec<MachineRulesVm>,
    /// What the form starts with: the project's settings, every rule it sets.
    pub settings: RuleSettings,
    /// What Reset to defaults fills in.
    pub defaults: RuleSettings,
    /// "Reset to Defaults": drops the severities chosen; the dialog puts the limits back.
    pub reset: ActionVm,
    /// "Save": the form's settings, once its limits are right, then closing the dialog.
    pub save: SubmitVm<RulesSave>,
    pub close: ActionVm,
}

/// The Project settings form as it is edited: the settings, and whether a limit in it is not
/// one.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RulesForm {
    pub settings: RuleSettings,
    pub invalid: bool,
}

/// Save: sets the rules as the form has them, with the settings of rules the form does not show
/// kept as they are (`kept`, the project's).
#[derive(Clone, Debug, PartialEq)]
pub struct RulesSave {
    pub(crate) kept: RuleSettings,
}

impl Submit for RulesSave {
    type Input = RulesForm;

    fn refusal(&self, form: &RulesForm) -> Option<String> {
        form.invalid.then(|| "Correct the limits first.".to_owned())
    }

    fn command(&self, form: &RulesForm) -> Option<Command> {
        let mut settings = form.settings.0.clone();
        for setting in &self.kept.0 {
            if !settings.iter().any(|kept| kept.rule == setting.rule) {
                settings.push(setting.clone());
            }
        }
        Some(Command::Edit(Edit::RuleSettingsSet { settings: RuleSettings(settings) }))
    }
}

impl WorkspaceSettingsVm {
    /// The form's value for `rule`.
    pub fn setting<'a>(form: &'a RuleSettings, rule: &str) -> Option<&'a RuleSetting> {
        form.0.iter().find(|setting| setting.rule == rule)
    }

    /// What the form shows for `rule`: its value, else the rule's default, else a warning without
    /// a limit.
    pub fn current(&self, form: &RuleSettings, rule: &str) -> RuleSetting {
        Self::setting(form, rule)
            .or_else(|| Self::setting(&self.defaults, rule))
            .cloned()
            .unwrap_or(RuleSetting { rule: rule.to_owned(), severity: RuleSeverity::Warning, limit: None })
    }

    /// `form` with `setting` in place of its rule's.
    pub fn with(form: &RuleSettings, setting: RuleSetting) -> RuleSettings {
        let mut settings = form.clone();
        match settings.0.iter_mut().find(|kept| kept.rule == setting.rule) {
            Some(kept) => *kept = setting,
            None => settings.0.push(setting),
        }
        settings
    }
}

/// A machine's own rules, under its name: "Makera Z1".
#[derive(Clone, Debug, PartialEq)]
pub struct MachineRulesVm {
    pub name: String,
    pub rules: Vec<RuleRowVm>,
}

/// A rule's row: its name, explained in its tooltip, its limit and its severity.
#[derive(Clone, Debug, PartialEq)]
pub struct RuleRowVm {
    pub id: String,
    pub label: String,
    pub description: String,
    /// "Error", "Warning" or "Ignore": how the project reports it, each option choosing itself.
    pub severity: SelectFieldVm,
    /// The severity the select shows, which Save sets.
    pub shown: RuleSeverity,
    /// Its limit, typed into the form: its unit, and the range a project sets it in ("Max
    /// cutting feed must be from 1 to 100,000 mm/min.", "Max cutting feed is required.").
    pub limit: Option<NumberFieldVm>,
}
