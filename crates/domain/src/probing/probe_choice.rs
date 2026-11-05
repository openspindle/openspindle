//! Which library probe a probing operation takes on a setup: the probes that can perform its
//! strategy on the setup's machine, the one a new operation takes, and what choosing one changes
//! for the setup's other operations (the table entry it replaces, the operations it strands).

use crate::machines::catalog::definition_for_setup;
use crate::operations::operation::{Operation, OperationSource, ProbingSource};
use crate::setup::setup::{Setup, SetupTool};
use crate::tools::tool::{Tool, probe_profile};

use super::strategies::{runs_with, strategy_refuses, strategy_unsupported};
use super::strategy::{MachineProbing, StrategyId};

/// The library probes that can perform a strategy on a machine (`runs_with`), in the library's
/// order, each with why it refuses it in the number it would go in.
pub fn strategy_probes<'a>(
    strategy: StrategyId,
    library: &'a [Tool],
    machine: &MachineProbing,
) -> Vec<(&'a Tool, Option<String>)> {
    library
        .iter()
        .filter_map(|tool| {
            let profile = probe_profile(tool).filter(|profile| runs_with(strategy, profile, machine))?;
            let number = machine.slot(profile).or(tool.post_process.number);
            Some((tool, strategy_refuses(strategy, tool, number, machine)))
        })
        .collect()
}

/// The table entry a probe would take over: the number the machine's firmware needs it in, while
/// that holds another tool.
pub fn replaced_entry<'a>(plate: &'a Setup, tool: &Tool, machine: &MachineProbing) -> Option<&'a SetupTool> {
    let slot = probe_profile(tool).and_then(|profile| machine.slot(profile))?;
    plate
        .tools
        .iter()
        .find(|entry| entry.number == Some(slot) && entry.tool_id.as_ref().is_some_and(|id| *id != tool.id))
}

/// The probe a new operation of a strategy takes on a setup: the one the
/// table already holds in the number the machine needs it in; else one whose number holds no
/// other tool; else the first.
pub fn default_probe<'a>(
    strategy: StrategyId,
    plate: &Setup,
    library: &'a [Tool],
    machine: &MachineProbing,
) -> Option<&'a Tool> {
    let tools: Vec<&Tool> = strategy_probes(strategy, library, machine)
        .into_iter()
        .filter(|(_, refused)| refused.is_none())
        .map(|(tool, _)| tool)
        .collect();
    let in_slot = |tool: &&&Tool| {
        probe_profile(tool).and_then(|profile| machine.slot(profile)).is_some_and(|slot| {
            plate
                .tools
                .iter()
                .any(|entry| entry.number == Some(slot) && entry.tool_id.as_deref() == Some(&tool.id))
        })
    };
    tools
        .iter()
        .find(in_slot)
        .or_else(|| tools.iter().find(|tool| replaced_entry(plate, tool, machine).is_none()))
        .or_else(|| tools.first())
        .copied()
}

/// The other probing operations bound to a table number whose strategy the machine supports but
/// could not perform with `tool` there, by name.
pub fn stranded_by(
    plate: &Setup,
    number: Option<i64>,
    tool: &Tool,
    machine: &MachineProbing,
    except: Option<&str>,
) -> Vec<String> {
    let profile = probe_profile(tool);
    plate
        .operations
        .iter()
        .filter(|operation| Some(operation.id.as_str()) != except)
        .filter(|operation| operation.tools.iter().any(|binding| binding.setup == number))
        .filter_map(|operation| {
            let OperationSource::Probing(source) = &operation.source else { return None };
            let strategy = source.strategy();
            if strategy_unsupported(strategy, machine).is_some() {
                return None;
            }
            (!profile.is_some_and(|profile| runs_with(strategy, profile, machine)))
                .then(|| operation.name.clone())
        })
        .collect()
}

/// The table entry that choosing a probe replaces for other operations too, and how many of them
/// use it.
pub fn shared_replacement<'a>(
    plate: &'a Setup,
    operation: &Operation,
    source: &ProbingSource,
    tool: &Tool,
    machine: &MachineProbing,
) -> Option<(&'a SetupTool, usize)> {
    let profile = probe_profile(tool)?;
    let local = machine.slot(profile).unwrap_or(source.probe());
    let number = operation
        .tools
        .iter()
        .find(|binding| binding.local == Some(local))
        .map_or(Some(local), |binding| binding.setup);
    // Outside the probe slots, a shared entry keeps its tool and the operation moves instead.
    if !definition_for_setup(plate).is_some_and(|kit| kit.tool_numbers.is_probe(number)) {
        return None;
    }
    let entry = plate
        .tools
        .iter()
        .find(|item| item.number == number && item.tool_id.as_ref().is_some_and(|id| *id != tool.id))?;
    let others = plate
        .operations
        .iter()
        .filter(|item| item.id != operation.id && item.tools.iter().any(|binding| binding.setup == number))
        .count();
    (others > 0).then_some((entry, others))
}
