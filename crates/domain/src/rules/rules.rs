//! Every rule the app checks, in one list.

use std::collections::HashMap;
use std::sync::LazyLock;

use openspindle_machine_contract::command_rules::command_rules;

use crate::compile::generation::generation_rules;
use crate::compile::stock_depth::stock_depth_rules;
use crate::design_rules::common_rules::program_rules;
use crate::design_rules::move_rules::{move_rules, tool_diameter_rules, tool_length_rules};
use crate::diagnosis::rules::{alarm_rules, diagnosis_rules};
use crate::machines::catalog::MACHINE_DEFINITIONS;
use crate::machines::definition::MachineDefinition;
use crate::operations::part_rules::part_rules;
use crate::pcb::rules::pcb_rules;
use crate::probing::rules::probing_run_rules;
use crate::probing::tasks::grid::analysis::height_map_rules;
use crate::probing::tasks::grid::rules::{grid_rules, grid_run_rules};
use crate::probing::tasks::inspection::rules::inspection_rules;
use crate::probing::tasks::origin::rules::origin_rules;
use crate::probing::tasks::outline::rules::outline_rules;
use crate::probing::tasks::single_surface::rules::single_surface_rules;
use crate::setup::fixture_rules::fixture_rules;
use crate::setup::reference_rules::reference_rules;
use crate::setup::run_rules::setup_run_rules;
use crate::setup::setup_rules::setup_rules;
use crate::tools::tool_table::tool_rules;

use super::stages::{AnyRule, Stage, StageRule};

/// Every rule of every machine and those `definitions` add, in an order that counts: each chain's gates
/// in turn, move rules and then tool length rules before program rules in design results, and the
/// settings' rows (the move rules, the tool length rules, then the program rules of every machine,
/// then each machine definition's own). In diagnosis's alarm chain, the machine definitions' own alarm findings come before the
/// generic alarm.
fn rules_with<'a>(kits: &[&MachineDefinition]) -> Vec<AnyRule<'a>> {
    let mut rules: Vec<AnyRule<'a>> = vec![];
    rules.extend(command_rules().into_iter().map(AnyRule::Command));
    rules.extend(setup_run_rules().into_iter().map(AnyRule::Run));
    rules.extend(probing_run_rules().into_iter().map(AnyRule::Run));
    rules.extend(grid_run_rules().into_iter().map(AnyRule::Run));
    rules.extend(tool_rules().into_iter().map(AnyRule::Tool));
    rules.extend(reference_rules().into_iter().map(AnyRule::Reference));
    rules.extend(setup_rules().into_iter().map(AnyRule::Setup));
    rules.extend(fixture_rules().into_iter().map(AnyRule::Setup));
    rules.extend(generation_rules().into_iter().map(AnyRule::Generation));
    rules.extend(grid_rules().into_iter().map(AnyRule::Operation));
    rules.extend(single_surface_rules().into_iter().map(AnyRule::Operation));
    rules.extend(origin_rules().into_iter().map(AnyRule::Operation));
    rules.extend(outline_rules().into_iter().map(AnyRule::Operation));
    rules.extend(inspection_rules().into_iter().map(AnyRule::Operation));
    rules.extend(stock_depth_rules().into_iter().map(AnyRule::Operation));
    rules.extend(pcb_rules().into_iter().map(AnyRule::Operation));
    rules.extend(part_rules().into_iter().map(AnyRule::Operation));
    rules.extend(move_rules().into_iter().map(AnyRule::Move));
    rules.extend(tool_length_rules().into_iter().map(AnyRule::ToolLength));
    rules.extend(tool_diameter_rules().into_iter().map(AnyRule::ToolDiameter));
    rules.extend(program_rules().into_iter().map(AnyRule::Program));
    for kit in kits {
        (kit.rules.program)(&mut rules);
    }
    rules.extend(height_map_rules().into_iter().map(AnyRule::HeightMap));
    rules.extend(diagnosis_rules().into_iter().map(AnyRule::Diagnosis));
    for kit in kits {
        (kit.rules.diagnosis)(&mut rules);
    }
    rules.extend(alarm_rules().into_iter().map(AnyRule::Diagnosis));
    rules
}

/// The rules a setup on `kit`'s machine is checked against: every machine's and its machine definition's own;
/// every machine's alone without a machine definition.
pub fn rules<'a>(kit: Option<&MachineDefinition>) -> Vec<AnyRule<'a>> {
    rules_with(kit.as_slice())
}

/// The one list, every machine definition's own rules included, as settings and results read what rules say of
/// themselves.
pub static RULES: LazyLock<Vec<AnyRule<'static>>> = LazyLock::new(|| rules_with(&MACHINE_DEFINITIONS));

static RULES_BY_ID: LazyLock<HashMap<&'static str, usize>> =
    LazyLock::new(|| RULES.iter().enumerate().map(|(index, rule)| (rule.id(), index)).collect());

/// A stage's rules for a setup on `kit`'s machine (`rules`), in list order, for `run_rules`.
pub fn rules_of<'a, S: Stage<'a>>(kit: Option<&MachineDefinition>) -> Vec<StageRule<S>> {
    rules(kit).into_iter().filter_map(S::pick).collect()
}

/// The rule with an id; None for an id no rule has.
pub fn rule_by_id(id: &str) -> Option<&'static AnyRule<'static>> {
    RULES_BY_ID.get(id).and_then(|&index| RULES.get(index))
}
