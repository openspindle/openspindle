//! The firmware configuration editor: the file's text, bound to
//! the connection it was read on and written only by Save. Closing or reloading over unsaved
//! edits asks first ("Discard unsaved changes?").
//!
//! The text being edited is this dialog's own (egui memory), kept while the dialog shows the
//! same read of the file; a newer read or a save replaces it.

use egui::{Id, RectAlign, Ui};
use openspindle_present::{ConfigurationDialogVm, StatusLineVm, reason_of};

use super::{body_scroll, close_requested, footer_row, header_vm, just_opened, question};
use crate::theme::{line, space};
use crate::widgets::{self, ButtonSize, ButtonVariant, action_button, alert_vm, status_text, submit_button};
use crate::{Intents, ids};

/// The text's share of the window's height, and its least height.
const TEXT_SHARE: f32 = 0.48;
const TEXT_MIN_HEIGHT: f32 = 256.0;

/// What waits on "Discard unsaved changes?".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Asked {
    Close,
    Reload,
}

/// The text being edited, and what it was made from.
#[derive(Clone, Debug, Default)]
struct Draft {
    /// The file's key (`ConfigurationFileVm::key`) the text started from.
    key: String,
    text: String,
    /// The text differs from the saved one.
    changed: bool,
    /// What is wrong with the text, checked when it changes.
    problem: Option<StatusLineVm>,
    asked: Option<Asked>,
}

pub fn show(ui: &mut Ui, vm: &ConfigurationDialogVm, out: &mut Intents) {
    let id = Id::unique(ids::DIALOG).with("configuration");
    if just_opened(ui) {
        ui.data_mut(|d| d.remove::<Draft>(id));
    }
    let mut draft = ui.data_mut(|d| d.remove_temp::<Draft>(id)).unwrap_or_default();
    let key = vm.file.as_ref().map_or("", |file| file.key.as_str());
    if draft.key != key {
        draft = Draft { key: key.to_owned(), ..Default::default() };
        if let Some(file) = &vm.file {
            draft.text = file.content.to_string();
            draft.problem = vm.save.problem(&draft.text);
        }
    }

    header_vm(ui, &vm.header, out);
    body_scroll(ui, id.with("body"), |ui| {
        ui.spacing_mut().item_spacing.y = space::S4;
        if let Some(failure) = &vm.failure {
            alert_vm(ui, failure, out);
        }
        if let Some(changed) = &vm.connection_changed {
            alert_vm(ui, changed, out);
        }
        if let Some(loading) = &vm.loading {
            widgets::loading(ui, loading);
        }
        if let Some(status) = &vm.status {
            status_text(ui, status);
        }
        if let Some(file) = &vm.file {
            if editor(ui, id.with("text"), &mut draft.text, &file.editable) {
                draft.changed = draft.text.as_str() != &*file.content;
                draft.problem = vm.save.problem(&draft.text);
            }
            if let Some(problem) = draft.problem.as_ref().filter(|_| draft.changed) {
                status_text(ui, problem);
            }
            let status = match draft.changed {
                true => Some(&file.unsaved),
                false => file.saved.as_ref(),
            };
            if let Some(status) = status {
                status_text(ui, status);
            }
        }
    });

    // Reload's command waits (`answer`) until any unsaved edits may go.
    let mut held = Intents::default();
    let mut reload = false;
    footer_row(
        ui,
        |ui| reload = action_button(ui, &vm.reload, ButtonVariant::Outline, &mut held).clicked(),
        |ui| {
            let style = (ButtonVariant::Default, ButtonSize::Default);
            submit_button(ui, &vm.save, &draft.text, style, false, out);
        },
    );
    let mut asked = reload.then_some(Asked::Reload);
    if draft.asked.is_none() && vm.close.enabled() && close_requested(ui) {
        asked = Some(Asked::Close);
    }
    if let Some(action) = asked {
        match draft.changed {
            true => draft.asked = Some(action),
            false => answer(action, vm, out),
        }
    }
    if let Some(action) = draft.asked {
        let confirm = match action {
            Asked::Close => &vm.discard_close,
            Asked::Reload => &vm.discard_reload,
        };
        match question(ui, id.with("discard"), confirm) {
            // Closing drops the edits with the dialog; a reload replaces them once it returns.
            Some(1) => {
                draft.asked = None;
                answer(action, vm, out);
            }
            Some(_) => draft.asked = None,
            None => {}
        }
    }
    ui.data_mut(|d| d.insert_temp(id, draft));
}

/// Closes or reloads, once any unsaved edits may go.
fn answer(action: Asked, vm: &ConfigurationDialogVm, out: &mut Intents) {
    let target = match action {
        Asked::Close => &vm.close,
        Asked::Reload => &vm.reload,
    };
    if target.enabled() {
        out.extend(target.commands().cloned());
    }
}

/// The file's text in the code face, as tall as a share of the window, scrolling; refused by
/// `editable`, it shows the text with the reason as its tooltip. Returns whether it changed.
fn editor(ui: &mut Ui, id: Id, text: &mut String, editable: &openspindle_present::Availability) -> bool {
    let height = (ui.ctx().content_rect().height() * TEXT_SHARE).max(TEXT_MIN_HEIGHT);
    let rows = ((height - 2.0 * space::S1_5) / line::XS_RELAXED) as usize;
    let response = widgets::text_area(ui, id, text, rows, editable.allowed);
    match reason_of(editable) {
        Some(reason) => widgets::tooltip(response, reason, RectAlign::TOP).changed(),
        None => response.changed(),
    }
}
