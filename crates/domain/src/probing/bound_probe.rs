//! The probe a probing operation selects, as its setup's table holds it.

use crate::operations::operation::{Operation, OperationSource, ProbingTask};
use crate::primitives::{capitalize, tool_number_text};
use crate::setup::setup::Setup;
use crate::tools::tool::{Tool, is_probe, probe_profile};

use super::strategy::{BoundProbe, MachineProbing, TaskMethod};

/// Why a probing operation has no probe its method can run with, and the setup's table entry
/// that assigning another tool to fixes, if any.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeFailure {
    pub message: String,
    pub tool_number: Option<i64>,
}

/// What each task does, as a machine that does not let a probe do it says.
fn action(task: ProbingTask) -> &'static str {
    match task {
        ProbingTask::Grid => "probe a height grid",
        ProbingTask::SingleSurface => "probe a single surface",
        ProbingTask::Outline => "trace an outline",
        ProbingTask::Origin => "find a work origin",
        ProbingTask::Inspection => "inspect",
    }
}

/// The probe a probing operation selects, as its setup's table holds it: the operation's binding
/// of its probe number, the table entry that binding maps it to, and the library tool the entry
/// holds, among `tools`. The tool must be a probe of known profile that the method runs with on
/// the machine, in the number the machine's firmware needs a probe of that profile in; failing,
/// it says whether the tool is no probe, a probe of unknown profile, one the method cannot probe
/// with or one the machine does not let do the task, and where a profile is at fault, that the
/// tool library corrects it. The library is read only through the table, as compiling's cache
/// expects. An operation that does not probe has no probe to bind.
pub fn bound_probe(
    operation: &Operation,
    plate: &Setup,
    tools: &[Tool],
    method: &TaskMethod,
    machine: &MachineProbing,
    machine_name: &str,
) -> Result<BoundProbe, ProbeFailure> {
    let OperationSource::Probing(source) = &operation.source else {
        return Err(ProbeFailure { message: "This operation does not probe.".to_owned(), tool_number: None });
    };
    let number = source.probe();
    let binding = operation.tools.iter().find(|item| item.local == Some(number));
    let entry = binding.and_then(|binding| plate.tools.iter().find(|tool| tool.number == binding.setup));
    let (Some(_), Some(entry)) = (binding, entry) else {
        let named = binding.map_or(Some(number), |binding| binding.setup);
        return Err(ProbeFailure {
            message: format!("{} is not in this setup's tool table.", capitalize(&tool_number_text(named))),
            tool_number: None,
        });
    };
    let table = entry.number;
    let named = capitalize(&tool_number_text(table));
    let fail = |message: String| Err(ProbeFailure { message, tool_number: table });
    let Some(tool_id) = &entry.tool_id else {
        return fail(format!("{named} has no tool assigned."));
    };
    let Some(tool) = tools.iter().find(|item| &item.id == tool_id) else {
        return fail(format!("{named} uses a tool that is no longer in the library."));
    };
    if !is_probe(tool) {
        return fail(format!("{named} holds {}, which is not a probe: assign a probe.", tool.name));
    }
    let Some(profile) = probe_profile(tool) else {
        return fail(format!(
            "{named} holds {}, a probe of unknown profile: say what it touches in the tool library, or assign another probe.",
            tool.name
        ));
    };
    if !method.accepts(profile, machine) {
        return fail(format!(
            "{named} holds {}, which cannot probe for this operation: assign a probe that can, or correct the probe's profile in the tool library.",
            tool.name
        ));
    }
    if !machine.probes(method.task(), profile) {
        return fail(format!(
            "{named} holds {}, but the {machine_name} does not {} with a probe like it: assign another probe, or correct the probe's profile in the tool library.",
            tool.name,
            action(method.task())
        ));
    }
    if let Some(slot) = machine.slot(profile)
        && table != Some(slot)
    {
        return Err(ProbeFailure {
            message: format!(
                "{} is in {}, but the {machine_name} needs it in T{slot}.",
                tool.name,
                tool_number_text(table)
            ),
            tool_number: None,
        });
    }
    Ok(BoundProbe { number, tool: tool.clone(), profile: profile.clone() })
}
