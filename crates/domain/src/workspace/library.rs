//! The tool library a workspace works on.

use std::collections::HashSet;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::tools::tool::{TOOL_COUNT_LIMIT, Tool};
use crate::workspace::workspace::WorkspaceState;

/// The tool library with its default. The app keeps them between launches; a
/// saved project carries a copy for other computers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceLibrary {
    pub tools: Arc<Vec<Tool>>,
    pub default_tool_id: Option<String>,
}

pub fn library_of(state: &WorkspaceState) -> WorkspaceLibrary {
    WorkspaceLibrary { tools: Arc::clone(&state.tools), default_tool_id: state.default_tool_id.clone() }
}

/// Whether two libraries are the same: the same list, not merely an equal one, and default.
pub fn same_library(a: &WorkspaceLibrary, b: &WorkspaceLibrary) -> bool {
    Arc::ptr_eq(&a.tools, &b.tools) && a.default_tool_id == b.default_tool_id
}

/// An opened project on the app's libraries, and how many of its tools the library gained.
#[derive(Debug, Clone, PartialEq)]
pub struct OpenedInLibrary {
    pub state: WorkspaceState,
    pub added: usize,
}

/// An opened project on the app's libraries. Its setups refer to library tools by id, so the
/// tools they use that the library lacks are added; a tool the library has stays as it is. The
/// project's other tools are not taken.
pub fn open_in_library(opened: &WorkspaceState, library: &WorkspaceLibrary) -> OpenedInLibrary {
    let known: HashSet<&str> = library.tools.iter().map(|tool| tool.id.as_str()).collect();
    let used: HashSet<&str> = opened
        .setups
        .iter()
        .flat_map(|plate| plate.tools.iter())
        .filter_map(|entry| entry.tool_id.as_deref().filter(|id| !id.is_empty()))
        .collect();
    let room = TOOL_COUNT_LIMIT.saturating_sub(library.tools.len());
    let added: Vec<Tool> = opened
        .tools
        .iter()
        .filter(|tool| used.contains(tool.id.as_str()) && !known.contains(tool.id.as_str()))
        .take(room)
        .cloned()
        .collect();
    let count = added.len();
    let tools = if added.is_empty() {
        Arc::clone(&library.tools)
    } else {
        let mut tools = Vec::with_capacity(library.tools.len() + count);
        tools.extend(library.tools.iter().cloned());
        tools.extend(added);
        Arc::new(tools)
    };
    let state = WorkspaceState { tools, default_tool_id: library.default_tool_id.clone(), ..opened.clone() };
    OpenedInLibrary { state, added: count }
}
