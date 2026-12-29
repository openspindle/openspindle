//! The dialog on show: each `Dialog` goes to the builder of the area that owns it. The generic
//! confirmations (unsaved changes, quitting while a job runs) are built here.

use openspindle_app::{AppState, Dialog, ShellCmd, UnsavedChoice};

use super::{
    action, anchors, cancel, configuration, connect, design_rules, device_coordinates, device_header, fusion,
    glossary, height_map, import, inspector_operation, materials, models, notices, pcb, settings, shell,
    tool_library, tool_list,
};
use crate::vm::{ConfirmVm, DialogVm};

pub(super) fn vm(
    state: &AppState,
    dialog: &Dialog,
    height_map: &mut height_map::GridMemo,
    nc_source: &mut inspector_operation::SourceMemo,
    tool_list: &mut tool_list::ListMemo,
) -> DialogVm {
    match dialog {
        Dialog::Settings => DialogVm::Settings(settings::dialog(state)),
        Dialog::ToolLibrary => DialogVm::ToolLibrary(tool_library::dialog(state, tool_list)),
        Dialog::Materials { model, material } => {
            DialogVm::Materials(Box::new(materials::dialog(state, model, material.as_ref())))
        }
        Dialog::ConfirmRemoveMaterial { model, id, name } => {
            DialogVm::Confirm(materials::confirm_remove(state, model, id, name))
        }
        Dialog::Connect => DialogVm::Connect(connect::dialog(state)),
        Dialog::UnsavedChanges(_) => DialogVm::Confirm(unsaved(state)),
        Dialog::ConfirmConnect(request) => DialogVm::Confirm(connect::confirm_connect(state, request)),
        Dialog::ConfirmDisconnect(request) => {
            DialogVm::Confirm(connect::confirm_disconnect(state, request.clone()))
        }
        Dialog::ConfirmQuitWhileRunning => DialogVm::Confirm(quit_while_running(state)),
        Dialog::ConfirmReset => DialogVm::Confirm(device_header::reset_dialog(state)),
        Dialog::ConfirmZero(axes) => DialogVm::Confirm(device_coordinates::zero_dialog(state, axes)),
        Dialog::SetWorkOffset => DialogVm::SetWorkOffset(device_coordinates::set_work_offset_dialog(state)),
        Dialog::HeightMap => DialogVm::HeightMap(height_map::dialog(state, height_map)),
        Dialog::DeviceConfiguration => DialogVm::Configuration(configuration::dialog(state)),
        Dialog::SaveAsAnchor { setup: plate, position } => {
            DialogVm::SaveAsAnchor(anchors::dialog(state, plate, *position))
        }
        Dialog::WriteAnchors(request) => DialogVm::WriteAnchors(anchors::write_dialog(state, request)),
        Dialog::Models(plate) => DialogVm::Models(models::dialog(state, plate.as_ref())),
        Dialog::ConfirmRemoveModel { id, name } => DialogVm::Confirm(models::confirm_remove(state, id, name)),
        Dialog::AddOperation(request) => {
            DialogVm::AddOperation(inspector_operation::add_dialog(state, request))
        }
        Dialog::Probing(request) => DialogVm::Probing(inspector_operation::probing_dialog(state, request)),
        Dialog::NcSource { setup: plate, operation } => {
            DialogVm::NcSource(inspector_operation::nc_source_dialog(state, plate, operation, nc_source))
        }
        Dialog::Import => DialogVm::Import(import::dialog(state)),
        Dialog::Fusion => DialogVm::Fusion(fusion::dialog(state)),
        Dialog::FusionSend(id) => DialogVm::Confirm(fusion::send_dialog(state, id)),
        Dialog::Pcb(request) => DialogVm::Pcb(pcb::dialog(state, request.as_ref())),
        Dialog::PcbTool { setup: plate, operation } => {
            DialogVm::PcbTool(pcb::tool_dialog(state, plate, operation))
        }
        Dialog::WorkspaceSettings => {
            DialogVm::WorkspaceSettings(design_rules::workspace_settings_dialog(state))
        }
        Dialog::DesignRules => DialogVm::DesignRules(design_rules::dialog(state)),
        Dialog::ErrorReport(report) => DialogVm::ErrorReport(notices::error_report_dialog(state, report)),
        Dialog::LoadIssues => DialogVm::LoadIssues(notices::load_issues_dialog(state)),
        Dialog::Glossary => DialogVm::Glossary(glossary::dialog(state)),
        Dialog::Licenses => DialogVm::Licenses(glossary::licenses_dialog(state)),
        Dialog::Agents => DialogVm::Agents(super::agents::agents_dialog(state)),
    }
}

/// Save, discard or cancel before something replaces the project.
fn unsaved(state: &AppState) -> ConfirmVm {
    let unsaved = |label: &str, choice: UnsavedChoice| action(state, label, shell(ShellCmd::Unsaved(choice)));
    ConfirmVm {
        title: "Save changes?".to_owned(),
        body: format!("{} has changes that are not saved.", super::shell::project_name(state)),
        actions: vec![
            unsaved("Cancel", UnsavedChoice::Cancel),
            unsaved("Don't Save", UnsavedChoice::Discard),
            unsaved("Save", UnsavedChoice::Save(None)),
        ],
        destructive: false,
        outside_closes: true,
    }
}

fn quit_while_running(state: &AppState) -> ConfirmVm {
    ConfirmVm {
        title: "Quit while the job runs?".to_owned(),
        body: "The job keeps running on the machine after OpenSpindle quits, and this app's Stop goes \
               away with it. Stop it on the machine if you need to."
            .to_owned(),
        actions: vec![cancel(state), action(state, "Quit", shell(ShellCmd::ConfirmQuit))],
        destructive: false,
        outside_closes: true,
    }
}
