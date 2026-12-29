//! Tool edits: the setup's tool table (assigning and renumbering), an operation's tools, and the
//! project's tool and stock libraries.

use openspindle_domain::workspace::workspace::WorkspaceCommand;
use openspindle_ports::{Edit, Refusal};

pub(super) fn command(edit: &Edit) -> Option<Result<WorkspaceCommand, Refusal>> {
    Some(match edit {
        Edit::ToolAssign { setup: plate, number, tool } => Ok(WorkspaceCommand::ToolAssign {
            setup_id: plate.0.clone(),
            number: *number,
            tool_id: tool.clone(),
        }),
        Edit::ToolRenumber { setup: plate, from, to } => {
            Ok(WorkspaceCommand::ToolRenumber { setup_id: plate.0.clone(), from: *from, to: *to })
        }
        Edit::OperationTools { setup: plate, operation, tools } => Ok(WorkspaceCommand::OperationTools {
            setup_id: plate.0.clone(),
            operation_id: operation.0.clone(),
            tools: tools.iter().map(|binding| (binding.number, binding.tool.clone())).collect(),
        }),
        Edit::LibraryTools { tools, default_tool } => {
            Ok(WorkspaceCommand::LibraryTools { tools: tools.clone(), default_tool_id: default_tool.clone() })
        }
        _ => return None,
    })
}
