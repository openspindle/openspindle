//! Operation edits: naming, suppressing, adding, duplicating, removing and moving operations
//! (within a setup and to another), pausing before one, and the parts of its toolpath it leaves
//! out.

use openspindle_domain::operations::operation::Operation;
use openspindle_domain::setup::setup::Setup;
use openspindle_domain::tools::tool_table::bound_tools;
use openspindle_domain::workspace::workspace::{WorkspaceCommand, WorkspaceState};
use openspindle_formats::platform::files::FILE_KINDS;
use openspindle_ports::{Edit, OperationId, Refusal, SetupId};

/// The setup and operation an edit names, or why it no longer can.
fn find<'a>(
    state: &'a WorkspaceState,
    plate: &SetupId,
    operation: &OperationId,
) -> Result<(&'a Setup, usize, &'a Operation), Refusal> {
    let gone = || Refusal::new("The operation no longer exists.");
    let plate = state.setups.iter().find(|candidate| candidate.id == plate.0).ok_or_else(gone)?;
    let index = plate.operations.iter().position(|candidate| candidate.id == operation.0).ok_or_else(gone)?;
    Ok((plate, index, &plate.operations[index]))
}

/// A copy's name: "copy" after the name, before a program file's extension.
fn copy_name(name: &str) -> String {
    let program = name.rsplit_once('.').filter(|(_, extension)| {
        FILE_KINDS.program.extensions.contains(&extension.to_ascii_lowercase().as_str())
    });
    match program {
        Some((stem, extension)) => format!("{stem} copy.{extension}"),
        None => format!("{name} copy"),
    }
}

/// A copy of the operation right after it, as a new operation of its own with the library tools
/// it has.
fn duplicate(
    state: &WorkspaceState,
    plate: &SetupId,
    operation: &OperationId,
    copy: &OperationId,
) -> Result<WorkspaceCommand, Refusal> {
    let (found, index, original) = find(state, plate, operation)?;
    let preferred: Vec<(Option<i64>, String)> = bound_tools(found, original).into_iter().collect();
    Ok(WorkspaceCommand::OperationAdd {
        setup_id: plate.0.clone(),
        operation: Operation {
            id: copy.0.clone(),
            name: copy_name(&original.name),
            revision: 0,
            tools: Vec::new(),
            ..original.clone()
        },
        preferred_tools: (!preferred.is_empty()).then_some(preferred),
        index: Some(index + 1),
    })
}

/// The operation moved to the end of another setup in one change, with the library tools it
/// has, numbered in that setup's own tool table.
fn move_to_setup(
    state: &WorkspaceState,
    plate: &SetupId,
    operation: &OperationId,
    to_plate: &SetupId,
) -> Result<WorkspaceCommand, Refusal> {
    let (found, _, original) = find(state, plate, operation)?;
    if plate == to_plate {
        return Err(Refusal::new("The operation is on that setup already."));
    }
    if !state.setups.iter().any(|candidate| candidate.id == to_plate.0) {
        return Err(Refusal::new("That setup is no longer in the project."));
    }
    let preferred: Vec<(Option<i64>, String)> = bound_tools(found, original).into_iter().collect();
    Ok(WorkspaceCommand::Batch {
        commands: vec![
            WorkspaceCommand::OperationRemove {
                setup_id: plate.0.clone(),
                operation_id: operation.0.clone(),
            },
            WorkspaceCommand::OperationAdd {
                setup_id: to_plate.0.clone(),
                operation: Operation { tools: Vec::new(), ..original.clone() },
                preferred_tools: (!preferred.is_empty()).then_some(preferred),
                index: None,
            },
        ],
    })
}

pub(super) fn command(edit: &Edit, state: &WorkspaceState) -> Option<Result<WorkspaceCommand, Refusal>> {
    match edit {
        Edit::OperationDuplicate { setup: plate, operation, copy } => {
            return Some(duplicate(state, plate, operation, copy));
        }
        Edit::OperationMoveToSetup { setup: plate, operation, to_plate } => {
            return Some(move_to_setup(state, plate, operation, to_plate));
        }
        _ => {}
    }
    Some(Ok(match edit {
        Edit::RenameOperation { setup: plate, operation, name } => WorkspaceCommand::OperationRename {
            setup_id: plate.0.clone(),
            operation_id: operation.0.clone(),
            name: name.clone(),
        },
        Edit::SuppressOperation { setup: plate, operation, suppressed } => {
            WorkspaceCommand::OperationSuppress {
                setup_id: plate.0.clone(),
                operation_id: operation.0.clone(),
                value: *suppressed,
            }
        }
        Edit::OperationAdd { setup: plate, operation, preferred_tools, index } => {
            let operation = operation.as_ref().clone();
            let preferred: Vec<(Option<i64>, String)> =
                preferred_tools.iter().map(|binding| (binding.number, binding.tool.clone())).collect();
            WorkspaceCommand::OperationAdd {
                setup_id: plate.0.clone(),
                operation,
                preferred_tools: (!preferred.is_empty()).then_some(preferred),
                index: index.map(|index| index as usize),
            }
        }
        Edit::OperationRemove { setup: plate, operation } => {
            WorkspaceCommand::OperationRemove { setup_id: plate.0.clone(), operation_id: operation.0.clone() }
        }
        Edit::OperationMove { setup: plate, operation, index } => WorkspaceCommand::OperationMove {
            setup_id: plate.0.clone(),
            operation_id: operation.0.clone(),
            index: *index as usize,
        },
        Edit::OperationStopBefore { setup: plate, operation, stop_before } => {
            WorkspaceCommand::OperationStopBefore {
                setup_id: plate.0.clone(),
                operation_id: operation.0.clone(),
                value: *stop_before,
            }
        }
        Edit::OperationSuppressParts { setup: plate, operation, points } => {
            WorkspaceCommand::OperationSuppressParts {
                setup_id: plate.0.clone(),
                operation_id: operation.0.clone(),
                points: points.clone(),
            }
        }
        _ => return None,
    }))
}
