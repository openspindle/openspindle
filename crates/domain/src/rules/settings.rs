//! How a project sets its rules: checking its settings against the rules, the
//! settings form's rows, and the settings a project saves.

use openspindle_machine_contract::Invalid;
use openspindle_nc::numbers::{grouped_decimal, number_text};
use openspindle_rules::{RuleLimit, RuleSetting, RuleSettings, RuleUnit};

use super::rules::{RULES, rule_by_id};

/// At most this many rules set by a project.
const MAX_RULE_SETTINGS: usize = 200;

/// A unit as limits name it.
fn unit_text(unit: RuleUnit) -> &'static str {
    match unit {
        RuleUnit::Millimetres => "mm",
        RuleUnit::MillimetresPerMinute => "mm/min",
    }
}

/// A rule's limit as a project sets it: a number within the rule's range,
/// for a rule with a limit; none, for a rule without.
pub fn validate_rule_limit(label: &str, limit: Option<RuleLimit>, value: Option<f64>) -> Result<(), Invalid> {
    let Some(RuleLimit { unit, min, max, .. }) = limit else {
        return match value {
            None => Ok(()),
            Some(_) => Err(Invalid::new(format!("{label} has no limit."))),
        };
    };
    let Some(value) = value else {
        return Err(Invalid::new(format!("{label} is required.")));
    };
    if value < min || value > max {
        return Err(Invalid::new(format!(
            "{label} must be from {} to {} {}.",
            number_text(min),
            grouped_decimal(max),
            unit_text(unit)
        )));
    }
    Ok(())
}

/// Whether an id is one a project may set a rule by.
fn is_rule_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'/' || byte == b'-')
}

/// How a project reports its rules, and their limits, by rule id: only
/// the configurable rules it sets otherwise than they are by default. Settings of rules this app
/// does not know are refused.
pub fn validate_rule_settings(settings: &RuleSettings) -> Result<(), Invalid> {
    if !settings.keys().all(|id| is_rule_id(id)) {
        return Err(Invalid::new("A rule setting's id is invalid."));
    }
    if settings.len() > MAX_RULE_SETTINGS {
        return Err(Invalid::new(format!("A project sets at most {MAX_RULE_SETTINGS} rules.")));
    }
    for (id, setting) in settings {
        let Some(rule) = rule_by_id(id) else {
            return Err(Invalid::new(format!("{id} is not a rule.")));
        };
        if !rule.configurable() {
            return Err(Invalid::new(format!("{} is not a setting.", rule.label())));
        }
        validate_rule_limit(rule.label(), rule.limit(), setting.limit)?;
    }
    Ok(())
}

/// Settings as the settings form edits them: every configurable rule as the project reports it
/// and with its limit for a rule with one. (The map orders them by id; the form lists rules in
/// `RULES` order.)
pub fn settings_form(settings: &RuleSettings) -> RuleSettings {
    RULES
        .iter()
        .filter(|rule| rule.configurable())
        .map(|rule| {
            let (severity, limit) = rule.setting(settings);
            (rule.id().to_string(), RuleSetting { severity, limit: rule.limit().map(|_| limit) })
        })
        .collect()
}

/// Settings as a project saves them: without the rules it sets as they are by default, so a project
/// follows the rules' defaults where it sets nothing.
pub fn saved_rule_settings(settings: &RuleSettings) -> RuleSettings {
    settings
        .iter()
        .filter(|(id, setting)| {
            rule_by_id(id).is_some_and(|rule| {
                setting.severity != rule.severity()
                    || setting.limit != rule.limit().map(|limit| limit.default)
            })
        })
        .map(|(id, setting)| (id.clone(), *setting))
        .collect()
}

/// Whether two projects' settings report every rule alike, at the same limits, once saved.
pub fn same_rule_settings(a: &RuleSettings, b: &RuleSettings) -> bool {
    saved_rule_settings(a) == saved_rule_settings(b)
}
