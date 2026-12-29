//! The strategies OpenSpindle knows and the methods that perform them on a machine

use std::collections::{HashMap, HashSet};

use crate::compile::toolpath_bounds::setup_machining;
use crate::machines::catalog::{NO_DEFINITION, definition_for_setup};
use crate::operations::operation::{
    Operation, OperationOverrides, OperationSource, ProbingSource, ProbingSourceOf, create_operation,
};
use crate::setup::setup::Setup;
use crate::tools::tool::{ProbeProfile, Tool, probe_profile};

use super::generic::inspection::GENERIC_INSPECTION;
use super::generic::outline_trace::GENERIC_TRACE;
use super::generic::surface_touch::GENERIC_TOUCH;
use super::parameters::reads_all;
use super::strategy::{
    Generation, InspectionMethod, MachineProbing, StrategyContext, StrategyId, TaskMethod, TaskReads,
    TaskSpecs,
};
use super::tasks::inspection::params::InspectionStrategy;
use super::tasks::origin::params::OriginStrategy;

/// OpenSpindle's own methods, which a machine runs where it gives what they are made of
/// (`ProbingMethod::runs_on`).
static GENERIC_METHODS: [TaskMethod; 3] = [
    TaskMethod::SingleSurface(GENERIC_TOUCH),
    TaskMethod::Outline(GENERIC_TRACE),
    TaskMethod::Inspection(GENERIC_INSPECTION),
];

/// What a probing operation is shown as: its strategy's label.
pub fn probing_label(source: &ProbingSource) -> &'static str {
    source.strategy().label()
}

/// The methods that perform a strategy on a machine: its firmware's cycles first, then the
/// generic methods it runs.
pub fn strategy_methods(strategy: StrategyId, machine: &MachineProbing) -> Vec<&TaskMethod> {
    let performs =
        |method: &TaskMethod| method.task() == strategy.task() && method.strategies().contains(&strategy);
    machine
        .cycles
        .iter()
        .filter(|method| performs(method))
        .chain(GENERIC_METHODS.iter().filter(|method| performs(method) && method.runs_on(machine)))
        .collect()
}

/// Whether a machine supports a strategy at all, having a method for it: None where it does,
/// otherwise why not.
pub fn strategy_unsupported(strategy: StrategyId, machine: &MachineProbing) -> Option<String> {
    strategy_methods(strategy, machine)
        .is_empty()
        .then(|| format!("This machine does not support {}.", strategy.label()))
}

/// Why a strategy cannot run on a setup whatever its settings, no method of it running there
/// (`ProbingMethod::blocked`): the first method's reason, or that the machine does not support
/// it; None where it can.
pub fn strategy_blocked(strategy: StrategyId, plate: &Setup, machine: &MachineProbing) -> Option<String> {
    let reasons: Vec<Option<String>> = strategy_methods(strategy, machine)
        .into_iter()
        .map(|method| method.blocked(plate, machine))
        .collect();
    if reasons.is_empty() {
        return strategy_unsupported(strategy, machine);
    }
    if reasons.iter().any(Option::is_none) {
        return None;
    }
    reasons.into_iter().next().flatten()
}

/// Whether a probe with this profile can perform a strategy on a machine: a method of it can
/// probe with it, and the machine's firmware lets that probe do the strategy's task.
pub fn runs_with(strategy: StrategyId, profile: &ProbeProfile, machine: &MachineProbing) -> bool {
    machine.probes(strategy.task(), profile)
        && strategy_methods(strategy, machine).iter().any(|method| method.accepts(profile, machine))
}

/// Why a probe tool cannot perform a strategy on a machine although a method of it accepts the
/// probe (`ProbingMethod::refuses`), naming the tool and `number`, the setup's table entry that
/// holds it: the first such method's reason where none takes it; None where one does, or where
/// none accepts it (`runs_with` says so).
pub fn strategy_refuses(
    strategy: StrategyId,
    tool: &Tool,
    number: Option<i64>,
    machine: &MachineProbing,
) -> Option<String> {
    let profile = probe_profile(tool);
    let reasons: Vec<Option<String>> = strategy_methods(strategy, machine)
        .into_iter()
        .filter(|method| profile.is_some_and(|profile| method.accepts(profile, machine)))
        .map(|method| method.refuses(tool, number))
        .collect();
    if reasons.iter().any(Option::is_none) {
        return None;
    }
    reasons.into_iter().next().flatten()
}

/// Why a method cannot run on a setup with a probing operation's parameters
/// (`ProbingMethod::blocked`); a method of another task reads them as absent.
fn blocked_with(
    method: &TaskMethod,
    plate: &Setup,
    machine: &MachineProbing,
    source: &ProbingSource,
) -> Option<String> {
    match (method, source) {
        (TaskMethod::Grid(method), ProbingSource::Grid(source)) => {
            method.blocked.and_then(|blocked| blocked(plate, machine, Some(&source.params)))
        }
        (TaskMethod::SingleSurface(method), ProbingSource::SingleSurface(source)) => {
            method.blocked.and_then(|blocked| blocked(plate, machine, Some(&source.params)))
        }
        (TaskMethod::Outline(method), ProbingSource::Outline(source)) => {
            method.blocked.and_then(|blocked| blocked(plate, machine, Some(&source.params)))
        }
        (TaskMethod::Origin(method), ProbingSource::Origin(source)) => {
            method.blocked.and_then(|blocked| blocked(plate, machine, Some(&source.params)))
        }
        (TaskMethod::Inspection(inspection), ProbingSource::Inspection(source)) => {
            inspection.method.blocked.and_then(|blocked| blocked(plate, machine, Some(&source.params)))
        }
        _ => method.blocked(plate, machine),
    }
}

/// The method that writes a probing operation's NC on a machine: the first of its strategy's
/// methods (`strategy_methods`) not blocked on its setup with its parameters, a cycle of the
/// machine's before a generic one; else the first, whose NC then says why it cannot. Without a
/// setup, the first. None where the machine has no method for the strategy.
pub fn method_for<'m>(
    source: &ProbingSource,
    machine: &'m MachineProbing,
    plate: Option<&Setup>,
) -> Option<&'m TaskMethod> {
    let methods = strategy_methods(source.strategy(), machine);
    let runs = |method: &&TaskMethod| {
        plate.is_none_or(|plate| blocked_with(method, plate, machine, source).is_none())
    };
    methods.iter().copied().find(runs).or_else(|| methods.first().copied())
}

/// The ranges the method that writes a probing operation's NC on a machine (`method_for`) gives
/// its parameters, of the operation's task; None where the machine does not probe or has no
/// method for its strategy.
pub fn method_specs(
    source: &ProbingSource,
    machine: Option<&MachineProbing>,
    plate: Option<&Setup>,
) -> Option<TaskSpecs> {
    let machine = machine?;
    Some(method_for(source, machine, plate)?.parameters(machine))
}

/// Which of its task's numeric parameters a method reads with an operation's parameters, as its
/// form shows them (`ProbingMethod::reads`): all of them where it does not say. None for a method
/// of another task than the operation's.
pub fn method_reads(
    method: &TaskMethod,
    source: &ProbingSource,
    machine: &MachineProbing,
) -> Option<TaskReads> {
    Some(match (method, source) {
        (TaskMethod::Grid(method), ProbingSource::Grid(source)) => TaskReads::Grid(
            method
                .reads
                .map_or_else(|| reads_all(&(method.parameters)(machine)), |reads| reads(&source.params)),
        ),
        (TaskMethod::SingleSurface(method), ProbingSource::SingleSurface(source)) => {
            TaskReads::SingleSurface(
                method
                    .reads
                    .map_or_else(|| reads_all(&(method.parameters)(machine)), |reads| reads(&source.params)),
            )
        }
        (TaskMethod::Outline(method), ProbingSource::Outline(source)) => TaskReads::Outline(
            method
                .reads
                .map_or_else(|| reads_all(&(method.parameters)(machine)), |reads| reads(&source.params)),
        ),
        (TaskMethod::Origin(method), ProbingSource::Origin(source)) => TaskReads::Origin(
            method
                .reads
                .map_or_else(|| reads_all(&(method.parameters)(machine)), |reads| reads(&source.params)),
        ),
        (TaskMethod::Inspection(inspection), ProbingSource::Inspection(source)) => {
            let method = &inspection.method;
            TaskReads::Inspection(
                method
                    .reads
                    .map_or_else(|| reads_all(&(method.parameters)(machine)), |reads| reads(&source.params)),
            )
        }
        _ => return None,
    })
}

/// Why a method writes the machine's work offset whatever a probing operation's Override WCS says
/// (`ProbingMethod::forces_work_offset`); None where it follows it, never sets one, or is of
/// another task than the operation's.
pub fn forced_work_offset(method: &TaskMethod, source: &ProbingSource) -> Option<String> {
    match (method, source) {
        (TaskMethod::Grid(method), ProbingSource::Grid(source)) => {
            method.forces_work_offset.map(|forced| forced(&source.params))
        }
        (TaskMethod::SingleSurface(method), ProbingSource::SingleSurface(source)) => {
            method.forces_work_offset.map(|forced| forced(&source.params))
        }
        (TaskMethod::Outline(method), ProbingSource::Outline(source)) => {
            method.forces_work_offset.map(|forced| forced(&source.params))
        }
        (TaskMethod::Origin(method), ProbingSource::Origin(source)) => {
            method.forces_work_offset.map(|forced| forced(&source.params))
        }
        (TaskMethod::Inspection(inspection), ProbingSource::Inspection(source)) => {
            inspection.method.forces_work_offset.map(|forced| forced(&source.params))
        }
        _ => None,
    }
}

/// A probing operation's Override WCS, for the tasks that set a work offset: a touch-off's (work
/// Z) and an origin's. None for the others, which never set one.
pub fn override_wcs(source: &ProbingSource) -> Option<bool> {
    match source {
        ProbingSource::SingleSurface(source) => Some(source.params.override_wcs),
        ProbingSource::Origin(source) => Some(source.params.override_wcs),
        ProbingSource::Grid(_) | ProbingSource::Outline(_) | ProbingSource::Inspection(_) => None,
    }
}

/// The source with Override WCS set; None for a task that has none (`override_wcs`).
pub fn with_override_wcs(source: &ProbingSource, on: bool) -> Option<ProbingSource> {
    let mut next = source.clone();
    match &mut next {
        ProbingSource::SingleSurface(source) => source.params.override_wcs = on,
        ProbingSource::Origin(source) => source.params.override_wcs = on,
        ProbingSource::Grid(_) | ProbingSource::Outline(_) | ProbingSource::Inspection(_) => return None,
    }
    Some(next)
}

/// A probing operation's NC with a method (`method_for`), or why there is none; None for a
/// method of another task.
pub fn generate_probing(
    method: &TaskMethod,
    source: &ProbingSource,
    input: StrategyContext<'_>,
) -> Option<Generation> {
    Some(match (method, source) {
        (TaskMethod::Grid(method), ProbingSource::Grid(source)) => {
            (method.generate)(&input.with(&source.params))
        }
        (TaskMethod::SingleSurface(method), ProbingSource::SingleSurface(source)) => {
            (method.generate)(&input.with(&source.params))
        }
        (TaskMethod::Outline(method), ProbingSource::Outline(source)) => {
            (method.generate)(&input.with(&source.params))
        }
        (TaskMethod::Origin(method), ProbingSource::Origin(source)) => {
            (method.generate)(&input.with(&source.params))
        }
        (TaskMethod::Inspection(inspection), ProbingSource::Inspection(source)) => {
            (inspection.method.generate)(&input.with(&source.params))
        }
        _ => return None,
    })
}

/// A new probing operation, and the number to bind to its probe in the setup's table.
#[derive(Debug, Clone, PartialEq)]
pub struct NewProbingOperation {
    pub operation: Operation,
    /// The probe's library id by the number the operation selects it by, which binding the
    /// operation's tools binds (`bind_tools`).
    pub preferred_tools: HashMap<Option<i64>, String>,
}

/// A new probing operation with a library probe and a strategy the setup's machine supports
/// (`strategy_unsupported`): named after the strategy, with the defaults of the method that
/// would run it on the setup fitted to the setup, selecting the probe by the number the
/// machine's firmware needs it in, or else by its post-processor number or the lowest free one.
/// `preferred_tools` binds that number to the probe in the setup's table when the operation is
/// added (`bind_tools`). Fails for a strategy the machine does not support, which is never
/// offered.
pub fn new_probing_operation(
    plate: &Setup,
    tool: &Tool,
    strategy: StrategyId,
    machine: &MachineProbing,
) -> Result<NewProbingOperation, String> {
    let methods = strategy_methods(strategy, machine);
    let method = methods
        .iter()
        .find(|method| method.blocked(plate, machine).is_none())
        .or_else(|| methods.first())
        .ok_or_else(|| format!("This machine does not support {}.", strategy.label()))?;
    let kit = definition_for_setup(plate).ok_or(NO_DEFINITION)?;
    let probe = probe_profile(tool)
        .and_then(|profile| machine.slot(profile))
        .or(tool.post_process.number)
        .or_else(|| {
            let used: HashSet<Option<i64>> = plate.tools.iter().map(|entry| entry.number).collect();
            kit.tool_numbers.lowest_free(&used)
        })
        .ok_or_else(|| "The setup's tool table holds every tool number its machine takes.".to_owned())?;
    let machining = setup_machining(plate, kit);
    let id = strategy;
    let source = match method {
        TaskMethod::Grid(method) => ProbingSource::Grid(ProbingSourceOf {
            probe,
            params: (method.defaults)(plate, &(method.parameters)(machine), &machining, id),
        }),
        TaskMethod::SingleSurface(method) => ProbingSource::SingleSurface(ProbingSourceOf {
            probe,
            params: (method.defaults)(plate, &(method.parameters)(machine), &machining, id),
        }),
        TaskMethod::Outline(method) => ProbingSource::Outline(ProbingSourceOf {
            probe,
            params: (method.defaults)(plate, &(method.parameters)(machine), &machining, id),
        }),
        TaskMethod::Origin(method) => ProbingSource::Origin(ProbingSourceOf {
            probe,
            params: (method.defaults)(plate, &(method.parameters)(machine), &machining, id),
        }),
        TaskMethod::Inspection(InspectionMethod { method, .. }) => {
            ProbingSource::Inspection(ProbingSourceOf {
                probe,
                params: (method.defaults)(plate, &(method.parameters)(machine), &machining, id),
            })
        }
    };
    Ok(NewProbingOperation {
        operation: create_operation(
            strategy.label(),
            OperationSource::Probing(source),
            OperationOverrides::default(),
        ),
        preferred_tools: HashMap::from([(Some(probe), tool.id.clone())]),
    })
}

/// An operation's source with another strategy of its task, its other parameters kept. None for
/// a strategy of another task.
pub fn with_strategy(source: &ProbingSource, strategy: StrategyId) -> Option<ProbingSource> {
    if strategy.task() != source.task() {
        return None;
    }
    let mut next = source.clone();
    match &mut next {
        ProbingSource::Origin(origin) => origin.params.strategy = OriginStrategy::of(strategy)?,
        ProbingSource::Inspection(inspection) => {
            inspection.params.strategy = InspectionStrategy::of(strategy)?
        }
        // The task's one strategy: the source has it already.
        ProbingSource::Grid(_) | ProbingSource::SingleSurface(_) | ProbingSource::Outline(_) => {}
    }
    Some(next)
}
