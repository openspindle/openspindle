//! The one writer: a command applied to the workspace (`apply_command`), and the setups, parts,
//! tools and models it changes on the way.

use super::super::project_profile::{ProjectProfile, setup_on_project};
use super::super::saved_positions::{add_saved_position, remove_saved_position, rename_saved_position};
use crate::geometry::rotation::Frame3;
use crate::machines::catalog::{NO_DEFINITION, definition_for_setup};
use crate::models::composition::{Entity, GeometryRef, Model, NodeRef, OccurrenceSource, OwnRef, Relation};
use crate::models::library::is_definition_model;
use crate::models::model::ProjectModel;
use crate::operations::kinds::{ResolveContext, kind_of, resolve_operation};
use crate::operations::operation::{Operation, revise};
use crate::primitives::{normalize_text, schema_issue};
use crate::rules::settings::{same_rule_settings, saved_rule_settings, validate_rule_settings};
use crate::setup::active::is_suppressed;
use crate::setup::composition::{AssemblyModels, SetupModels};
use crate::setup::machine::{on_machine_model, with_anchors_read, with_table_top};
use crate::setup::part::{same_design, validate_part};
use crate::setup::setup::{
    Group, MIN_CORNER, Setup, setup_label, with_program_assembly, with_stock, without_use,
};
use crate::setup::tool_setter::{followed_tool_setter, validate_reading};
use crate::setup::uses::with_use_edit;
use crate::setup::work_origin::touched_work_origin;
use crate::tools::tool::Tool;
use crate::tools::tool_table::{
    BindOptions, ToolPreferences, assign_operation_tools, assign_tool, bind_tools, local_tools, prune_tools,
    renumber_tool,
};
use std::collections::HashSet;
use std::sync::Arc;

use super::*;

pub(super) fn find_setup<'a>(state: &'a WorkspaceState, plate_id: &str) -> Option<&'a Setup> {
    state.setups.iter().find(|plate| plate.id == plate_id).map(|plate| &**plate)
}

/// A setup's part occurrence of `part` where `relation` puts it, on the setup's assembly.
pub(super) fn setup_part_use(part: &Model, relation: Relation) -> crate::models::composition::Occurrence {
    crate::setup::setup::part_occurrence(
        &part.name,
        OccurrenceSource::Model { id: part.id.clone() },
        relation,
    )
}

/// The state with the model `part` placed as the part of the setup of `setup_id` where `place`
/// puts it (a relation of its part occurrence), kept as the project's. Other setups whose part is a
/// model of the same design (`same_design`) take `part` where they have theirs; their own place
/// for it stays, as a design's models share their coordinates.
pub(super) fn with_setup_part(
    state: &WorkspaceState,
    plate_id: &str,
    part: &Model,
    meshes: &[ProjectModel],
    place: impl Fn(&Setup) -> Result<Relation, String>,
) -> Outcome {
    validate_part(part).map_err(|invalid| invalid.0)?;
    let Some(target) = find_setup(state, plate_id) else {
        return Err("The setup no longer exists.".to_owned());
    };
    let placed_at = place(target)?;
    let mut models = state.models.clone();
    for mesh in meshes {
        mesh.validate().map_err(|invalid| invalid.0)?;
        models.insert(mesh.asset.id.clone(), mesh.clone());
    }
    let held =
        part.root.meshes().into_iter().all(|mesh| mesh.model_id().is_some_and(|id| models.contains_key(id)));
    if !held {
        return Err("The part's model is not in the project.".to_owned());
    }
    let of_design = |member: &crate::models::composition::Occurrence| match &member.model {
        OccurrenceSource::Model { id } if *id != part.id => state
            .used_models
            .iter()
            .find(|model| model.id == *id)
            .is_some_and(|model| same_design(model, part)),
        _ => false,
    };
    let plates = state
        .setups
        .iter()
        .map(|plate| {
            let held = plate.assembly.part_occurrence();
            let setup = if plate.id == plate_id {
                let mut setup = match held {
                    Some(held) => without_use(&plate.assembly, &held.id, &plate.source()),
                    None => plate.assembly.clone(),
                };
                let member = setup_part_use(part, placed_at.clone());
                setup.part = Some(member.id.clone());
                setup.occurrences.push(member);
                setup
            } else {
                let Some((held, relation)) =
                    held.filter(|held| of_design(held)).and_then(|held| Some((held, held.relation.clone()?)))
                else {
                    return plate.clone();
                };
                let mut setup = plate.assembly.clone();
                if let Some(slot) = setup.find_mut(&held.id) {
                    *slot = crate::models::composition::Occurrence {
                        id: held.id.clone(),
                        ..setup_part_use(part, relation)
                    };
                }
                setup
            };
            Arc::new(Setup { assembly: setup, ..(**plate).clone() })
        })
        .collect();
    let next = WorkspaceState { setups: plates, models, ..state.clone() };
    Ok(with_used_models(next, std::slice::from_ref(part)))
}

/// The state with `next` in place of the setup of its id; the other setups stay shared.
pub(super) fn replace_setup(state: &WorkspaceState, next: Setup) -> WorkspaceState {
    let next = Arc::new(next);
    let plates = state
        .setups
        .iter()
        .map(|plate| if plate.id == next.id { next.clone() } else { plate.clone() })
        .collect();
    WorkspaceState { setups: plates, ..state.clone() }
}

/// Setups a command made, each shared unless it is a new one.
pub(super) fn shared(plates: impl IntoIterator<Item = Setup>) -> Vec<Arc<Setup>> {
    plates.into_iter().map(Arc::new).collect()
}

/// Re-binds an operation's tools to what its NC currently selects: the numbers its kind knows
/// it selects, such as a probing operation's probe, whether or not its NC resolves, or else
/// those of its NC.
pub(super) fn rebind(
    plate: Setup,
    operation: &Operation,
    library: &[Tool],
    preferred: Option<&ToolPreferences>,
) -> Setup {
    let options = BindOptions { preferred, library: Some(library) };
    if let Some(known) = kind_of(operation).tools {
        return bind_tools(&plate, operation, &known(operation), options).setup;
    }
    // On a machine no machine definition has, nothing resolves: it keeps its bindings, as a pending one does.
    let Some(kit) = definition_for_setup(&plate) else { return plate };
    let resolved = resolve_operation(operation, &plate, &ResolveContext { definition: kit, tools: library });
    match resolved {
        // Pending operations keep their bindings until they have NC.
        Err(_) => plate,
        Ok(resolved) => bind_tools(&plate, operation, &local_tools(&resolved.nc), options).setup,
    }
}

/// The workspace with one of a setup's operations as `update` makes it, which may refuse;
/// `Ok(None)` from `update` leaves the operation as it is.
pub(super) fn update_operation(
    state: &WorkspaceState,
    plate_id: &str,
    operation_id: &str,
    update: impl FnOnce(&Operation, &Setup) -> Result<Option<Operation>, String>,
    rebind_tools: bool,
) -> Outcome {
    let plate = find_setup(state, plate_id);
    let found = plate.and_then(|plate| {
        plate.operations.iter().find(|item| item.id == operation_id).map(|item| (plate, item))
    });
    let Some((plate, operation)) = found else {
        return Err("The operation no longer exists.".to_owned());
    };
    let updated = update(operation, plate)?;
    // Nothing changed: keep the setup as it was, so a concurrent editor save is no conflict.
    if updated.is_none() && !plate.example {
        return Ok(state.clone());
    }
    let updated = updated.unwrap_or_else(|| operation.clone());
    let mut next = plate.clone();
    next.example = false;
    for item in &mut next.operations {
        if item.id == operation.id {
            *item = updated.clone();
        }
    }
    let next = if rebind_tools { rebind(next, &updated, &state.tools, None) } else { next };
    Ok(replace_setup(state, next))
}

/// The workspace with a setup as `update` makes it, which may refuse; `Ok(None)` from `update`
/// leaves the workspace as it was: nothing to save or redraw.
pub(super) fn update_setup(
    state: &WorkspaceState,
    plate_id: &str,
    update: impl FnOnce(&Setup) -> Result<Option<Setup>, String>,
) -> Outcome {
    let Some(plate) = find_setup(state, plate_id) else {
        return Err("The setup no longer exists.".to_owned());
    };
    match update(plate)? {
        Some(next) if next != *plate => Ok(replace_setup(state, next)),
        _ => Ok(state.clone()),
    }
}

/// The setup set up on the machine model `model`: its machine occurrence of it, named as it is, the
/// table's top a setter reading set kept where the model mounts its table.
pub(super) fn on_machine(plate: &Setup, model: &Model) -> Setup {
    Setup { assembly: on_machine_model(&plate.assembly, model), ..plate.clone() }
}

/// The single writer of workspace state: pure, and every refusal comes with a reason. What a
/// command brings in (setups, operations, sources, setups, groups, names) is held to the same
/// schemas storage checks on load, so nothing the workspace accepts is dropped on restart;
/// typed names are normalised rather than refused. Every setup holds the models its occurrences are of
/// (`with_setup_models`); every setup a
/// command brings in or changes, opened projects' too, keeps the work origin its touch-off sets
/// (`touched_work_origin`). `now` (ms since the epoch) dates the notices setting a setup up from
/// its program gives, and a work offset the machine reports.
///
/// (The tells changed setups by identity; here a setup a command brings in is changed, and
/// another one is where it differs from the setup of its id before.)
pub fn apply_command(state: &WorkspaceState, command: &WorkspaceCommand, now: f64) -> Outcome {
    let mut result = with_setup_models(command_result(state, command, now)?);
    let added: HashSet<&str> = match command {
        WorkspaceCommand::SetupsAdd { setups: plates, .. } => {
            plates.iter().map(|plate| plate.id.as_str()).collect()
        }
        _ => HashSet::new(),
    };
    let replaced = matches!(command, WorkspaceCommand::WorkspaceReplace { .. });
    for plate in &mut result.setups {
        // A setup the command left as it was is the same shared setup, or one equal to it.
        let kept = !replaced
            && !added.contains(plate.id.as_str())
            && state
                .setups
                .iter()
                .any(|before| Arc::ptr_eq(before, plate) || (before.id == plate.id && before == plate));
        if !kept && let Some(touched) = touched_work_origin(plate) {
            *plate = Arc::new(touched);
        }
    }
    Ok(result)
}

/// The workspace with each setup holding the models its occurrences are of (`SetupModels::of`), where it
/// did not; the other setups stay shared.
pub fn with_setup_models(state: WorkspaceState) -> WorkspaceState {
    let plates: Vec<Arc<Setup>> = state
        .setups
        .iter()
        .map(|plate| {
            let models = SetupModels::of(&plate.assembly, &state.used_models);
            match models == plate.models {
                true => plate.clone(),
                false => Arc::new(Setup { models, ..(**plate).clone() }),
            }
        })
        .collect();
    WorkspaceState { setups: plates, ..state }
}

/// The state keeping `models` (the Models library's) where its setups use them and it does not
/// keep them yet.
pub(super) fn with_used_models(state: WorkspaceState, models: &[Model]) -> WorkspaceState {
    let used: Vec<&str> = state
        .setups
        .iter()
        .flat_map(|plate| plate.assembly.occurrences())
        .filter_map(|member| match &member.model {
            OccurrenceSource::Model { id } => Some(id.as_str()),
            _ => None,
        })
        .collect();
    let added: Vec<Model> = models
        .iter()
        .filter(|model| used.contains(&model.id.as_str()) && !is_definition_model(&model.id))
        .filter(|model| !state.used_models.iter().any(|held| held.id == model.id))
        .cloned()
        .collect();
    if added.is_empty() {
        return state;
    }
    let mut kept = state.used_models.as_ref().clone();
    kept.extend(added);
    WorkspaceState { used_models: Arc::new(kept), ..state }
}

/// What one command makes of the workspace, before setups keep their touched work origin.
pub(super) fn command_result(state: &WorkspaceState, command: &WorkspaceCommand, now: f64) -> Outcome {
    use WorkspaceCommand as Command;
    match command {
        Command::SetupsAdd { setups: added, select, models, .. } => {
            // The empty setup is a placeholder: the first setup of the user's own replaces it,
            // and takes the name given to it unless it has its own.
            let kept: Vec<&Arc<Setup>> = state.setups.iter().filter(|plate| !plate.example).collect();
            if kept.len() + added.len() > 100 {
                return Err("A workspace holds at most 100 setups.".to_owned());
            }
            let mut incoming: Vec<Setup> = added
                .iter()
                .map(|plate| {
                    let setup = setup_on_project(&plate.assembly, &state.project.profile);
                    Setup { assembly: setup, ..plate.clone() }
                })
                .collect();
            for (index, plate) in incoming.iter().enumerate() {
                if let Some(issue) = schema_issue(plate.validate()) {
                    return Err(format!("{}: {issue}", setup_label(plate, kept.len() + index)));
                }
            }
            let mut ids: HashSet<&str> = kept.iter().map(|plate| plate.id.as_str()).collect();
            for plate in &incoming {
                if !ids.insert(plate.id.as_str()) {
                    return Err("The workspace already holds this setup.".to_owned());
                }
            }
            let name = state.setups.iter().find(|plate| plate.example).map(|plate| plate.name.clone());
            if let (Some(first), Some(name)) = (incoming.first_mut(), name)
                && !name.is_empty()
                && first.name.is_empty()
            {
                first.name = name;
            }
            let plates: Vec<Arc<Setup>> = kept.into_iter().cloned().chain(shared(incoming)).collect();
            let selected = if *select == Some(true) {
                added.first().map(|plate| plate.id.clone())
            } else {
                state.selected_setup_id.clone()
            };
            let selected_plate_id = if plates.iter().any(|plate| Some(&plate.id) == selected.as_ref()) {
                selected
            } else {
                plates.first().map(|plate| plate.id.clone())
            };
            Ok(with_used_models(
                WorkspaceState { setups: plates, selected_setup_id: selected_plate_id, ..state.clone() },
                models,
            ))
        }
        Command::SetupKeep { setup_id: plate_id } => update_setup(state, plate_id, |plate| {
            Ok(plate.example.then(|| Setup { example: false, ..plate.clone() }))
        }),
        Command::SetupRemove { setup_id: plate_id } => {
            let plates: Vec<Arc<Setup>> =
                state.setups.iter().filter(|plate| &plate.id != plate_id).cloned().collect();
            let selected_plate_id = if state.selected_setup_id.as_ref() == Some(plate_id) {
                plates.first().map(|plate| plate.id.clone())
            } else {
                state.selected_setup_id.clone()
            };
            Ok(WorkspaceState { setups: plates, selected_setup_id: selected_plate_id, ..state.clone() })
        }
        Command::SetupSelect { setup_id: plate_id } => {
            if let Some(id) = plate_id
                && find_setup(state, id).is_none()
            {
                return Err("The setup no longer exists.".to_owned());
            }
            Ok(WorkspaceState { selected_setup_id: plate_id.clone(), ..state.clone() })
        }
        Command::SetupMove { setup_id: plate_id, target_id } => {
            let from = state.setups.iter().position(|plate| &plate.id == plate_id);
            let to = state.setups.iter().position(|plate| &plate.id == target_id);
            let (Some(from), Some(to)) = (from, to) else {
                return Err("The setup no longer exists.".to_owned());
            };
            let mut plates = state.setups.clone();
            let moved = plates.remove(from);
            plates.insert(to.min(plates.len()), moved);
            Ok(WorkspaceState { setups: plates, ..state.clone() })
        }
        Command::SetupRename { setup_id: plate_id, name } => {
            let name = normalize_text(name);
            update_setup(state, plate_id, |plate| {
                Ok((name != plate.name).then(|| Setup { name, ..plate.clone() }))
            })
        }
        Command::SetupStockRemove { setup_id: plate_id } => update_setup(state, plate_id, |plate| {
            let setup = with_stock(&plate.assembly, None, &plate.source());
            Ok((setup != plate.assembly).then(|| Setup {
                assembly: setup,
                stock_from_program: false,
                ..plate.clone()
            }))
        }),
        Command::ProjectModel { model, edit } => {
            let Some(index) = state.used_models.iter().position(|held| held.id == *model) else {
                return Err("The project no longer has this model.".to_owned());
            };
            let changed = state.used_models[index].apply(edit).map_err(|invalid| invalid.0)?;
            let mut kept = state.used_models.as_ref().clone();
            kept[index] = changed;
            Ok(WorkspaceState { used_models: Arc::new(kept), ..state.clone() })
        }
        Command::SetupPart { setup_id: plate_id, part: None, .. } => update_setup(state, plate_id, |plate| {
            Ok(plate.assembly.part_occurrence().map(|held| Setup {
                assembly: without_use(&plate.assembly, &held.id, &plate.source()),
                ..plate.clone()
            }))
        }),
        Command::SetupPart { setup_id: plate_id, part: Some(part), meshes } => {
            part.validate().map_err(|invalid| invalid.0)?;
            // On the setup's work origin, where its program had the design.
            with_setup_part(state, plate_id, &part.model, meshes, |plate| {
                let wcs = plate.assembly.wcs.as_ref().ok_or("The setup has no work origin.")?;
                Ok(Relation::Joint {
                    to: GeometryRef::new(&NodeRef::root(wcs), Entity::Origin),
                    origin: OwnRef::default(),
                    offset: part.at,
                })
            })
        }
        Command::SetupPartModel { setup_id: plate_id, part, meshes } => {
            with_setup_part(state, plate_id, part, meshes, |plate| {
                // Its box's min corner (a part may carry exact STEP geometry, which has no box
                // body), as its Origin moved back by that corner.
                let by = OwnRef::default();
                let on = match (plate.stock(), definition_for_setup(plate)) {
                    (Some(stock), _) => GeometryRef::new(&NodeRef::root(&stock.id), MIN_CORNER),
                    (None, Some(kit)) => kit.point(&kit.table_origin),
                    (None, None) => return Err(NO_DEFINITION.to_owned()),
                };
                let corner = part.root.bounds().ok_or("The part's model draws nothing.")?.min;
                Ok(Relation::Joint { to: on, origin: by, offset: Frame3::at(corner.map(|min| -min)) })
            })
        }
        Command::SetupAssists { setup_id: plate_id, patch } => update_setup(state, plate_id, |plate| {
            Ok(patch
                .assists
                .filter(|assists| *assists != plate.assists)
                .map(|assists| Setup { assists, ..plate.clone() }))
        }),
        Command::SetupOccurrence { setup_id: plate_id, edit, model } => {
            let mut added = None;
            let next = update_setup(state, plate_id, |plate| {
                let (next, model) = with_use_edit(plate, edit, model.as_deref())?;
                added = model;
                Ok(Some(next))
            })?;
            Ok(with_used_models(next, added.as_slice()))
        }
        Command::SetupMachine { setup_id: plate_id, model } => {
            model.validate().map_err(|invalid| invalid.0)?;
            let next = update_setup(state, plate_id, |plate| Ok(Some(on_machine(plate, model))))?;
            Ok(with_used_models(next, std::slice::from_ref(&**model)))
        }
        Command::SetupsMachine { device_id } => {
            let profile = ProjectProfile { device_id: device_id.clone() };
            let mut next = WorkspaceState {
                project: WorkspaceProject { profile, ..state.project.clone() },
                ..state.clone()
            };
            // A setup on no device yet is for it; one on a device stays on that one.
            let unbound =
                state.setups.iter().filter(|plate| device_id.is_some() && plate.assembly.device_id.is_none());
            for plate in unbound {
                let mut assigned = (**plate).clone();
                assigned.assembly.device_id = device_id.clone();
                next = replace_setup(&next, assigned);
            }
            Ok(next)
        }
        Command::ModelsPut { models } => {
            let mut kept = state.used_models.as_ref().clone();
            let mut changed = false;
            for model in models {
                if let Some(held) = kept.iter_mut().find(|held| held.id == model.id)
                    && *held != *model
                {
                    model.validate().map_err(|invalid| invalid.0)?;
                    *held = model.clone();
                    changed = true;
                }
            }
            if !changed {
                return Ok(state.clone());
            }
            // A machine model may have moved its table: a table posed by a setter reading follows.
            let source = AssemblyModels(&kept);
            let plates = state
                .setups
                .iter()
                .map(|plate| {
                    let setup = with_table_top(&plate.assembly, &source);
                    match setup == plate.assembly {
                        true => plate.clone(),
                        false => Arc::new(Setup { assembly: setup, ..(**plate).clone() }),
                    }
                })
                .collect();
            Ok(WorkspaceState { setups: plates, used_models: Arc::new(kept), ..state.clone() })
        }
        Command::AnchorsSync { device_id, read } => {
            read.validate().map_err(|invalid| invalid.0)?;
            let plates: Vec<Arc<Setup>> = state
                .setups
                .iter()
                .map(|plate| match with_anchors_read(&plate.assembly, device_id, read, &plate.source()) {
                    Some(setup) => Arc::new(Setup { assembly: setup, ..(**plate).clone() }),
                    None => plate.clone(),
                })
                .collect();
            Ok(WorkspaceState { setups: plates, ..state.clone() })
        }
        Command::ToolSetterSync { device_id, reading } => {
            validate_reading(device_id, reading)
                .map_err(|_| "The tool setter reading is not valid.".to_owned())?;
            let plates: Vec<Arc<Setup>> = state
                .setups
                .iter()
                .map(|plate| {
                    followed_tool_setter(plate, device_id, reading)
                        .map(Arc::new)
                        .unwrap_or_else(|| plate.clone())
                })
                .collect();
            Ok(WorkspaceState { setups: plates, ..state.clone() })
        }
        Command::SetupProgramAssembly { setup_id: plate_id, program } => {
            let Some(plate) = find_setup(state, plate_id) else {
                return Err("The setup no longer exists.".to_owned());
            };
            let next = with_program_assembly(plate, program, now);
            if next == *plate {
                return Ok(state.clone());
            }
            if let Some(issue) = schema_issue(next.validate()) {
                return Err(issue);
            }
            Ok(with_used_models(replace_setup(state, next), &program.models))
        }
        Command::SetupDismissNotice { setup_id: plate_id, notice_id } => {
            update_setup(state, plate_id, |plate| {
                let mut next = plate.clone();
                next.notices.retain(|item| &item.id != notice_id);
                Ok(Some(next))
            })
        }
        Command::OperationAdd { setup_id: plate_id, operation, preferred_tools, index } => {
            update_setup(state, plate_id, |plate| {
                if plate.operations.len() >= 100 {
                    return Err("A setup holds at most 100 operations.".to_owned());
                }
                if plate.operations.iter().any(|item| item.id == operation.id) {
                    return Err("The setup already holds this operation.".to_owned());
                }
                if let Some(issue) = schema_issue(operation.validate()) {
                    return Err(format!("{}: {issue}", operation.name));
                }
                let mut next = Setup { example: false, ..plate.clone() };
                let at = index.map_or(next.operations.len(), |index| index.min(next.operations.len()));
                next.operations.insert(at, operation.clone());
                let preferred: Option<ToolPreferences> =
                    preferred_tools.as_ref().map(|tools| tools.iter().cloned().collect());
                Ok(Some(rebind(next, operation, &state.tools, preferred.as_ref())))
            })
        }
        Command::OperationRemove { setup_id: plate_id, operation_id } => {
            update_setup(state, plate_id, |plate| {
                if !plate.operations.iter().any(|item| &item.id == operation_id) {
                    return Ok(None);
                }
                let mut next = Setup { example: false, ..plate.clone() };
                next.operations.retain(|operation| &operation.id != operation_id);
                Ok(Some(prune_tools(next)))
            })
        }
        Command::OperationMove { setup_id: plate_id, operation_id, index } => {
            update_setup(state, plate_id, |plate| {
                let Some(from) = plate.operations.iter().position(|operation| &operation.id == operation_id)
                else {
                    return Err("The operation no longer exists.".to_owned());
                };
                let mut operations: Vec<Operation> = plate
                    .operations
                    .iter()
                    .filter(|operation| &operation.id != operation_id)
                    .cloned()
                    .collect();
                let at = (*index).min(operations.len());
                // Moving to where it already is changes nothing.
                if at == from {
                    return Ok(None);
                }
                operations.insert(at, plate.operations[from].clone());
                Ok(Some(Setup { operations, example: false, ..plate.clone() }))
            })
        }
        Command::OperationRename { setup_id: plate_id, operation_id, name } => {
            let name = normalize_text(name);
            update_operation(
                state,
                plate_id,
                operation_id,
                |operation, _| {
                    if name.is_empty() {
                        return Err("Enter a name.".to_owned());
                    }
                    Ok((name != operation.name)
                        .then(|| revise(operation, |revised| revised.name.clone_from(&name))))
                },
                false,
            )
        }
        Command::OperationStopBefore { setup_id: plate_id, operation_id, value } => update_operation(
            state,
            plate_id,
            operation_id,
            |operation, _| {
                Ok((*value != operation.stop_before)
                    .then(|| revise(operation, |revised| revised.stop_before = *value)))
            },
            false,
        ),
        Command::OperationSuppress { setup_id: plate_id, operation_id, value } => update_operation(
            state,
            plate_id,
            operation_id,
            |operation, _| {
                if *value == is_suppressed(operation) {
                    return Ok(None);
                }
                // Absent is false, as operations are saved without it.
                Ok(Some(revise(operation, |revised| revised.suppressed = value.then_some(true))))
            },
            false,
        ),
        Command::OperationSuppressParts { setup_id: plate_id, operation_id, points } => update_operation(
            state,
            plate_id,
            operation_id,
            |operation, _| {
                let current = operation.suppressed_parts.as_deref().unwrap_or_default();
                if points.as_slice() == current {
                    return Ok(None);
                }
                // Absent for none, as operations are saved without it.
                Ok(Some(revise(operation, |revised| {
                    revised.suppressed_parts = (!points.is_empty()).then(|| points.clone());
                })))
            },
            false,
        ),
        Command::OperationSource { setup_id: plate_id, operation_id, source, expected_revision } => {
            update_operation(
                state,
                plate_id,
                operation_id,
                |operation, _| {
                    if expected_revision.is_some_and(|revision| revision != operation.revision) {
                        return Err("The operation changed since it was read.".to_owned());
                    }
                    match schema_issue(source.validate()) {
                        Some(issue) => Err(issue),
                        None => Ok(Some(revise(operation, |revised| revised.source = source.clone()))),
                    }
                },
                true,
            )
        }
        Command::OperationTools { setup_id: plate_id, operation_id, tools } => {
            update_setup(state, plate_id, |plate| {
                assign_operation_tools(plate, operation_id, tools, &state.tools).map(Some)
            })
        }
        Command::ToolAssign { setup_id: plate_id, number, tool_id } => {
            update_setup(state, plate_id, |plate| assign_tool(plate, *number, tool_id.as_deref()).map(Some))
        }
        Command::ToolRenumber { setup_id: plate_id, from, to } => {
            update_setup(state, plate_id, |plate| renumber_tool(plate, *from, *to).map(Some))
        }
        Command::GroupsSet { setup_id: plate_id, groups } => {
            let groups: Vec<Group> = groups
                .iter()
                .map(|group| {
                    let name = normalize_text(&group.name);
                    Group { name: if name.is_empty() { "Group".to_owned() } else { name }, ..group.clone() }
                })
                .collect();
            let issue = groups
                .iter()
                .find_map(|group| schema_issue(group.validate()))
                .or_else(|| (groups.len() > 500).then(|| "Too many groups.".to_owned()));
            if let Some(issue) = issue {
                return Err(issue);
            }
            update_setup(state, plate_id, |plate| {
                Ok((plate.groups != groups).then(|| Setup { groups, ..plate.clone() }))
            })
        }
        Command::ToolsAdd { tools } => {
            let new: Vec<Tool> = tools
                .iter()
                .filter(|tool| !state.tools.iter().any(|own| own.id == tool.id))
                .cloned()
                .collect();
            if new.is_empty() {
                return Ok(state.clone());
            }
            let mut all = (*state.tools).clone();
            all.extend(new);
            Ok(WorkspaceState { tools: Arc::new(all), ..state.clone() })
        }
        Command::LibraryTools { tools, default_tool_id } => {
            // Setups keep their references: a deleted tool dangles and blocks Run until reassigned.
            let requested = default_tool_id.as_ref().unwrap_or(&state.default_tool_id);
            // The default tool survives the change; otherwise the first tool becomes the default.
            let default_tool_id = match requested {
                Some(id) if tools.iter().any(|tool| &tool.id == id) => Some(id.clone()),
                _ => tools.first().map(|tool| tool.id.clone()),
            };
            Ok(WorkspaceState { tools: Arc::new(tools.clone()), default_tool_id, ..state.clone() })
        }
        Command::ProjectSaved { file_name } => {
            let mut next = state.clone();
            next.project.file_name.clone_from(file_name);
            Ok(next)
        }
        Command::HeightMapStore { map } => {
            let mut next = state.clone();
            next.height_maps.insert(map.device_id.clone(), map.clone());
            Ok(next)
        }
        Command::RuleSettingsSet { settings } => {
            if let Some(issue) = schema_issue(validate_rule_settings(settings)) {
                return Err(issue);
            }
            if same_rule_settings(&state.rule_settings, settings) {
                return Ok(state.clone());
            }
            Ok(WorkspaceState { rule_settings: saved_rule_settings(settings), ..state.clone() })
        }
        Command::SavedPositionAdd { position } => Ok(WorkspaceState {
            saved_positions: add_saved_position(&state.saved_positions, position)?,
            ..state.clone()
        }),
        Command::SavedPositionRename { id, name } => {
            match rename_saved_position(&state.saved_positions, id, name)? {
                Some(saved_positions) => Ok(WorkspaceState { saved_positions, ..state.clone() }),
                None => Ok(state.clone()),
            }
        }
        Command::SavedPositionRemove { id } => Ok(WorkspaceState {
            saved_positions: remove_saved_position(&state.saved_positions, id)?,
            ..state.clone()
        }),
        Command::WorkspaceReplace { state: replacement } => {
            let profile = &replacement.project.profile;
            let plates = replacement
                .setups
                .iter()
                .map(|plate| {
                    let setup = setup_on_project(&plate.assembly, profile);
                    if setup == plate.assembly {
                        plate.clone()
                    } else {
                        Arc::new(Setup { assembly: setup, ..(**plate).clone() })
                    }
                })
                .collect();
            Ok(WorkspaceState { setups: plates, ..(**replacement).clone() })
        }
        Command::Batch { commands } => {
            let mut next = state.clone();
            for item in commands {
                next = apply_command(&next, item, now)?;
            }
            Ok(next)
        }
    }
}
