//! Setup edits: selecting, naming, adding, keeping, removing and moving setups, their notices,
//! and their groups of sections.

use openspindle_domain::workspace::workspace::WorkspaceCommand;
use openspindle_ports::{Edit, Refusal};

use super::domain;

pub(super) fn command(edit: &Edit) -> Option<Result<WorkspaceCommand, Refusal>> {
    Some(Ok(match edit {
        Edit::SelectSetup(plate) => {
            WorkspaceCommand::SetupSelect { setup_id: plate.as_ref().map(|plate| plate.0.clone()) }
        }
        Edit::RenameSetup { setup: plate, name } => {
            WorkspaceCommand::SetupRename { setup_id: plate.0.clone(), name: name.clone() }
        }
        Edit::SetupsAdd { setups: plates, select } => WorkspaceCommand::SetupsAdd {
            setups: plates.clone(),
            select: select.then_some(true),
            models: Vec::new(),
        },
        Edit::SetupKeep { setup: plate } => WorkspaceCommand::SetupKeep { setup_id: plate.0.clone() },
        Edit::SetupRemove { setup: plate } => WorkspaceCommand::SetupRemove { setup_id: plate.0.clone() },
        Edit::SetupMove { setup: plate, target } => {
            WorkspaceCommand::SetupMove { setup_id: plate.0.clone(), target_id: target.0.clone() }
        }
        Edit::SetupDismissNotice { setup: plate, notice } => {
            WorkspaceCommand::SetupDismissNotice { setup_id: plate.0.clone(), notice_id: notice.clone() }
        }
        Edit::GroupsSet { setup: plate, groups } => match domain(groups, "group") {
            Ok(groups) => WorkspaceCommand::GroupsSet { setup_id: plate.0.clone(), groups },
            Err(refusal) => return Some(Err(refusal)),
        },
        _ => return None,
    }))
}
