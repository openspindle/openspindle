//! The project's design rule settings: `ruleSettings.set`, and the rules and settings the
//! Workspace settings dialog reads from the outline.

use std::sync::{Arc, OnceLock};

use openspindle_domain::machines::catalog::MACHINE_DEFINITIONS;
use openspindle_domain::rules::rules::RULES;
use openspindle_domain::rules::settings::settings_form;
use openspindle_domain::workspace::workspace::WorkspaceCommand;
use openspindle_ports::{Edit, Refusal, RuleLimit, RuleOutline, RuleSetting, RuleSettings, RuleSeverity};
use openspindle_rules::{self as contract, RuleUnit};
use serde_json::{Map, Value, json};

use super::record;

pub(super) fn command(edit: &Edit) -> Option<Result<WorkspaceCommand, Refusal>> {
    let Edit::RuleSettingsSet { settings } = edit else { return None };
    // The domain keeps them by rule id, in the order they were set.
    let mut by_rule = Map::new();
    for setting in &settings.0 {
        let mut entry = json!({ "severity": setting.severity });
        if let (Some(limit), Value::Object(fields)) = (setting.limit, &mut entry) {
            fields.insert("limit".to_owned(), json!(limit));
        }
        by_rule.insert(setting.rule.clone(), entry);
    }
    Some(
        record(&Value::Object(by_rule), "rule setting")
            .map(|settings| WorkspaceCommand::RuleSettingsSet { settings }),
    )
}

/// The project's settings as the settings form edits them (`settings_form`): every rule a
/// project sets, in the rules' order, as the project reports it and with its limit, then the
/// settings of rules this app does not know, as they are.
pub(crate) fn settings_outline(settings: &contract::RuleSettings) -> RuleSettings {
    RuleSettings(
        settings_form(settings)
            .into_iter()
            .map(|(rule, setting)| RuleSetting {
                rule,
                severity: severity(setting.severity),
                limit: setting.limit,
            })
            .collect(),
    )
}

/// Every rule, in the rules' order, for results to name them by; those a project sets
/// (`configurable`) are those of every machine, then each machine definition's own, named by its machine definition. The same
/// every time, so made once.
pub(crate) fn rule_outlines() -> Vec<RuleOutline> {
    static OUTLINES: OnceLock<Arc<[RuleOutline]>> = OnceLock::new();
    OUTLINES.get_or_init(|| RULES.iter().map(outline).collect()).to_vec()
}

fn outline(rule: &openspindle_domain::rules::stages::AnyRule<'static>) -> RuleOutline {
    let machine = MACHINE_DEFINITIONS
        .iter()
        .find(|kit| kit.own_rules().iter().any(|own| own.id() == rule.id()))
        .map(|kit| kit.name.to_owned());
    RuleOutline {
        id: rule.id().to_owned(),
        name: rule.label().to_owned(),
        description: rule.description().to_owned(),
        stage: rule.stage().to_owned(),
        configurable: rule.configurable(),
        severity: severity(rule.severity()),
        limit: rule.limit().map(|limit| RuleLimit {
            default: limit.default,
            min: Some(limit.min),
            max: Some(limit.max),
            unit: Some(
                match limit.unit {
                    RuleUnit::Millimetres => "mm",
                    RuleUnit::MillimetresPerMinute => "mm/min",
                }
                .to_owned(),
            ),
        }),
        machine,
    }
}

fn severity(severity: contract::RuleSeverity) -> RuleSeverity {
    match severity {
        contract::RuleSeverity::Error => RuleSeverity::Error,
        contract::RuleSeverity::Warning => RuleSeverity::Warning,
        contract::RuleSeverity::Ignore => RuleSeverity::Ignore,
    }
}
