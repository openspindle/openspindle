//! The Prepare toolbar: Move and Lock (arranging's), Probing and PCB,
//! then Check Design Rules and Project Settings; and the design rule results card under it.

use openspindle_app::{AppState, Command, Dialog, PrepareCmd, ShellCmd};
use openspindle_ports::SetupId;

use super::inspector_operation::{PCB_DESCRIPTION, PROBING_DESCRIPTION};
use super::{action, arrange, design_rules};
use crate::IconId;
use crate::vm::Availability;
use crate::vm::{ActionVm, PrepareToolbarVm};

pub(super) fn vm(state: &AppState) -> PrepareToolbarVm {
    let outline = &state.workspace.outline;
    let plate = outline.selected.clone();
    let open = |dialog| Command::Shell(ShellCmd::OpenDialog(dialog));
    // Without a setup, Probing opens for none: the app says there is no setup to add it to.
    let probing_plate = plate.clone().unwrap_or_else(|| SetupId::new(String::new()));
    let probing = action(state, "Probing", open(Dialog::Probing(probing_plate)));
    let check = match &plate {
        Some(_) => action(state, "Check Design Rules", Command::Prepare(PrepareCmd::DesignRules(true))),
        None => refused(
            state,
            "Check Design Rules",
            Command::Prepare(PrepareCmd::DesignRules(true)),
            "There is no setup to check.",
        ),
    };
    PrepareToolbarVm {
        move_tool: arrange::move_tool(state).action,
        lock_tool: arrange::lock_tool(state).action,
        probing: probing.with_icon(IconId::Crosshair).with_tooltip(PROBING_DESCRIPTION),
        pcb: action(state, "PCB", open(Dialog::Pcb(plate.clone())))
            .with_icon(IconId::CircuitBoard)
            .with_tooltip(PCB_DESCRIPTION),
        check: check
            .with_icon(IconId::ShieldCheck)
            .with_tooltip("List what the selected setup breaks of the design rules."),
        check_badge: design_rules::badge(state),
        settings: action(state, "Project Settings", open(Dialog::WorkspaceSettings))
            .with_icon(IconId::Settings2)
            .with_tooltip("Set the design rules a setup is checked against."),
        results: design_rules::results(state),
    }
}

fn refused(state: &AppState, label: &str, command: Command, reason: &str) -> ActionVm {
    refused_if(action(state, label, command), Some(reason.to_owned()))
}

/// `action`, unavailable for `reason` when there is one.
fn refused_if(mut action: ActionVm, reason: Option<String>) -> ActionVm {
    if let Some(reason) = reason {
        action.availability = Availability::unavailable(reason);
    }
    action
}
