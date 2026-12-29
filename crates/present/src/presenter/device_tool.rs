//! The Device Tool card (P09): the tool the machine holds, or the one chosen, as its tool card
//! (opening the tool library), Set Tool Number (without measuring) and Tool Change (the
//! machine's tool change); and the probing flow's Tool Selection, the same card alone.

use openspindle_app::{AppState, Command, ToolsCmd};
use openspindle_ports::{MachineCommand, MachineState, Tool};

use super::job_prompts::{TOOL_CHANGE, TOOL_INSTALLED};
use super::{action, card_header, inspector_tools, machine};
use crate::IconId;
use crate::vm::{ActionVm, DeviceToolVm, HeaderVm, ToolCardVm, ToolSelectionVm};

const SET_TOOL_NUMBER_HINT: &str = "Records the tool as the one in the spindle without measuring it.";
const TOOL_CHANGE_HINT: &str = "Waits for the tool to be installed, then measures it on the tool setter.";

pub(super) fn vm(state: &AppState) -> DeviceToolVm {
    let held = state.machine.snapshot.telemetry.as_ref().and_then(|t| t.tool_number()).map(i64::from);
    // The tool chosen in the library, else the held one.
    let (number, tool) = match &state.device.tool_pick {
        Some((number, id)) => (Some(*number), by_id(state, id)),
        None => (held, held.and_then(|number| numbered(state, number))),
    };
    let tool_number = number.and_then(|number| i32::try_from(number).ok()).filter(|number| *number >= 0);
    // Set Tool Number has nothing to set while the machine holds the tool already.
    let set = tool_number.filter(|_| number != held).map(|tool| {
        action(state, "Set Tool Number", machine(MachineCommand::SetTool { tool: f64::from(tool) }))
            .with_icon(IconId::Check)
            .with_tooltip(SET_TOOL_NUMBER_HINT)
    });
    let change = tool_number.map(|tool| {
        action(state, TOOL_CHANGE, machine(MachineCommand::ChangeTool { tool: f64::from(tool) }))
            .with_icon(IconId::ArrowLeftRight)
            .with_tooltip(TOOL_CHANGE_HINT)
    });
    let header = set.into_iter().chain(change).fold(card_header("Tool"), HeaderVm::with_action);
    DeviceToolVm { header, card: card(state, number, tool), installed: installed(state) }
}

/// The flow's Tool Selection: the tool its run needs, `number` (named `label` where the library
/// has no tool of that number), as the tool chosen in the library where it has that number.
pub(super) fn selection(state: &AppState, number: i64, label: &str) -> ToolSelectionVm {
    let picked = state.device.tool_pick.as_ref().filter(|(picked, _)| *picked == number);
    let tool = picked.and_then(|(_, id)| by_id(state, id)).or_else(|| numbered(state, number));
    let mut card = card(state, Some(number), tool);
    if tool.is_none() {
        label.clone_into(&mut card.name);
    }
    ToolSelectionVm { card, installed: installed(state) }
}

/// "Tool Installed" while a manual machine waits in Tool Change for the tool.
fn installed(state: &AppState) -> Option<ActionVm> {
    let snapshot = &state.machine.snapshot;
    let telemetry = snapshot.telemetry.as_ref();
    let waiting = telemetry.is_some_and(|t| t.state == MachineState::Tool);
    let atc = snapshot.features.is_some_and(|features| features.atc);
    (waiting && !atc).then(|| {
        action(state, TOOL_INSTALLED, machine(MachineCommand::ConfirmToolChange)).with_icon(IconId::Play)
    })
}

/// The tool `number` as its card shows it: its library tool, else its number; clicking it opens
/// the tool library to choose another.
fn card(state: &AppState, number: Option<i64>, tool: Option<&Tool>) -> ToolCardVm {
    let open = action(state, "Tool Library", Command::Tools(ToolsCmd::Load));
    let slot = number.filter(|number| *number >= 0).map(|number| format!("T{number}"));
    match (tool, number.filter(|number| *number >= 0)) {
        (Some(tool), _) => inspector_tools::card(Some(tool), "", slot, open),
        (None, Some(number)) => inspector_tools::named(format!("T{number}"), String::new(), slot, Some(open)),
        (None, None) => inspector_tools::card(None, "Select Tool", None, open),
    }
}

/// The library tool `id`: the project's, else a catalog's.
fn by_id<'a>(state: &'a AppState, id: &str) -> Option<&'a Tool> {
    state
        .workspace
        .outline
        .tools
        .iter()
        .find(|tool| tool.id == id)
        .or_else(|| state.tools.entry(id).map(|entry| &entry.tool))
}

/// The tool numbered `number`: the selected setup's table entry's, else the library tool of that
/// number (the project's, else a catalog's).
fn numbered(state: &AppState, number: i64) -> Option<&Tool> {
    let outline = &state.workspace.outline;
    let entry = outline
        .selected_setup()
        .and_then(|plate| plate.tools.iter().find(|entry| entry.number == Some(number)))
        .and_then(|entry| entry.tool.as_deref())
        .and_then(|id| by_id(state, id));
    let of_number = |tool: &&Tool| tool.post_process.number == Some(number);
    entry
        .or_else(|| outline.tools.iter().find(of_number))
        .or_else(|| state.tools.entries.iter().map(|entry| &entry.tool).find(of_number))
}
