//! What importing says of files it cannot use, and operations moved from the setup a file was
//! read as to another.

use crate::operations::operation::Operation;
use crate::primitives::new_id;
use crate::setup::setup::Setup;
use crate::tools::tool_table::{ToolPreferences, bound_tools};

/// A file that cannot be used, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileProblem {
    pub file_name: String,
    pub message: String,
}

/// An operation ready to add to another setup, with the library tools it had on its own.
#[derive(Debug, Clone, PartialEq)]
pub struct TransferableOperation {
    pub operation: Operation,
    pub preferred_tools: ToolPreferences,
}

/// A setup's operations, to add to another setup with the library tools they had on it.
pub fn transferable(plate: &Setup) -> Vec<TransferableOperation> {
    plate
        .operations
        .iter()
        .map(|operation| TransferableOperation {
            operation: Operation { id: new_id(), tools: Vec::new(), ..operation.clone() },
            preferred_tools: bound_tools(plate, operation),
        })
        .collect()
}

/// A problem's message on its own, or after its file name when it does not already name it.
fn describe_problem(problem: &FileProblem) -> String {
    let reason = problem.message.strip_suffix('.').unwrap_or(&problem.message);
    if reason.starts_with(&problem.file_name) {
        format!("{reason}.")
    } else {
        format!("{}: {reason}.", problem.file_name)
    }
}

/// The problems in sentences, one after another.
pub fn describe_problems(problems: &[FileProblem]) -> String {
    problems.iter().map(describe_problem).collect::<Vec<_>>().join(" ")
}
