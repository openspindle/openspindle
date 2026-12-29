//! The setup "Probe Anchor" on the project's machine: one Inside corner
//! probing with the first library probe that can do it on its machine, finding the corner
//! front-left of where the probe is; or why there is none.

use std::sync::Arc;

use crate::machines::catalog::NO_DEFINITION;
use crate::operations::operation::{Operation, OperationSource, ProbingSource};
use crate::probing::placement::ProbePlacement;
use crate::probing::strategies::{new_probing_operation, runs_with, strategy_unsupported};
use crate::probing::strategy::StrategyId;
use crate::probing::tasks::origin::params::Probe3dCorner;
use crate::setup::composition::SetupModels;
use crate::setup::machine::machine_model;
use crate::setup::setup::{AssemblyStart, PROBE_ANCHOR_PREFIX, Setup, create_setup, new_assembly};
use crate::tools::tool::probe_profile;
use crate::workspace::workspace::{WorkspaceCommand, WorkspaceState, apply_command, project_definition};

/// The strategy that finds an anchor's corner: the L-bracket's inner corner is one.
const STRATEGY: StrategyId = StrategyId::InsideCorner;
/// The setup's name.
const NAME: &str = "Probe Anchor";

/// The setup, with its probe bound in its tool table as `operation.add` binds it.
pub fn probe_anchor_setup(state: &WorkspaceState) -> Result<Setup, String> {
    let profile = &state.project.profile;
    let kit = project_definition(state).ok_or(NO_DEFINITION)?;
    let Some(machine) = kit.probing.as_ref() else {
        return Err(format!("The {} has no probing.", kit.name));
    };
    let strategy = STRATEGY;
    if let Some(reason) = strategy_unsupported(strategy, machine) {
        return Err(reason);
    }
    let probe = state
        .tools
        .iter()
        .find(|tool| probe_profile(tool).is_some_and(|profile| runs_with(strategy, profile, machine)))
        .ok_or_else(|| "The tool library has no 3D probe.".to_owned())?;
    // On the machine model of a setup on the project's device, else its machine definition's.
    let held = state.setups.iter().find(|plate| plate.assembly.device_id == profile.device_id);
    let model = held.and_then(|plate| machine_model(&plate.assembly, &plate.source()).cloned());
    let setup = new_assembly(AssemblyStart {
        definition: kit,
        machine: model.as_ref(),
        stock: None,
        device_id: profile.device_id.clone(),
    });
    let models = SetupModels::of(&setup, &state.used_models);
    // An id of its own, the same for the same workspace, so outlines of one document are equal.
    let id = (1..)
        .map(|n| format!("{PROBE_ANCHOR_PREFIX}{n}"))
        .find(|id| state.setups.iter().all(|plate| &plate.id != id))
        .unwrap_or_default();
    // It probes the bare bed: it has no stock.
    let plate = Setup { id: id.clone(), name: NAME.to_owned(), models, ..create_setup(setup, Vec::new()) };
    let added = new_probing_operation(&plate, probe, strategy, machine)?;
    let operation = Operation { id: format!("{id}-corner"), ..from_probe_position(added.operation) };
    // `operation.add` on a workspace of this setup alone binds the probe in its table.
    let alone = WorkspaceState { setups: vec![Arc::new(plate.clone())], ..state.clone() };
    let command = WorkspaceCommand::OperationAdd {
        setup_id: plate.id.clone(),
        operation,
        preferred_tools: Some(added.preferred_tools.into_iter().collect()),
        index: None,
    };
    let bound = apply_command(&alone, &command, 0.0)?;
    bound
        .setups
        .first()
        .map(|plate| Setup::clone(plate))
        .ok_or_else(|| "The probing setup was not made.".into())
}

/// The corner front-left of where the probe is, as at the first anchor.
fn from_probe_position(mut operation: Operation) -> Operation {
    if let OperationSource::Probing(ProbingSource::Origin(source)) = &mut operation.source {
        source.params.corner = Probe3dCorner::FrontLeft;
        source.params.placement = ProbePlacement::probe_position();
    }
    operation
}
