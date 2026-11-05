//! The project's saved positions: `savedPosition.add`, `savedPosition.rename` and
//! `savedPosition.remove` as the domain's, the time it was saved stamped here; and the domain's
//! saved positions as the outline's.

use openspindle_domain::workspace::saved_positions::{PositionSource as DomainSource, SavedPosition};
use openspindle_domain::workspace::workspace::{WorkspaceCommand, WorkspaceState};
use openspindle_ports::{
    Edit, OperationId, PositionSource, Refusal, SavedPositionId, SavedPositionOutline, SetupId,
};

use crate::workspace::now_ms;

pub(super) fn command(edit: &Edit) -> Option<Result<WorkspaceCommand, Refusal>> {
    let command = match edit {
        Edit::SavedPositionAdd { position, name, machine, device, source } => {
            WorkspaceCommand::SavedPositionAdd {
                position: SavedPosition {
                    id: position.to_string(),
                    name: name.clone(),
                    machine: *machine,
                    device: device.clone(),
                    source: match source {
                        PositionSource::Probed { setup: plate, operation } => DomainSource::Probed {
                            setup: plate.to_string(),
                            operation: operation.as_ref().map(ToString::to_string),
                        },
                        PositionSource::Manual => DomainSource::Manual,
                    },
                    created_at: now_ms(),
                },
            }
        }
        Edit::SavedPositionRename { position, name } => {
            WorkspaceCommand::SavedPositionRename { id: position.to_string(), name: name.clone() }
        }
        Edit::SavedPositionRemove { position } => {
            WorkspaceCommand::SavedPositionRemove { id: position.to_string() }
        }
        _ => return None,
    };
    Some(Ok(command))
}

/// The project's saved positions, in the order it keeps them.
pub(crate) fn outlines(state: &WorkspaceState) -> Vec<SavedPositionOutline> {
    state
        .saved_positions
        .iter()
        .map(|coordinate| SavedPositionOutline {
            id: SavedPositionId::new(coordinate.id.clone()),
            name: coordinate.name.clone(),
            machine: coordinate.machine,
            device: coordinate.device.clone(),
            source: match &coordinate.source {
                DomainSource::Probed { setup: plate, operation } => PositionSource::Probed {
                    setup: SetupId::new(plate.clone()),
                    operation: operation.clone().map(OperationId::new),
                },
                DomainSource::Manual => PositionSource::Manual,
            },
        })
        .collect()
}
