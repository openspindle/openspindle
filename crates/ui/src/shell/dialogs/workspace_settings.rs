//! The Project settings dialog:
//! its pages in a sidebar (Design rules, the only one), and the Design rules page, a row per rule
//! a project sets with its limit and severity, the rules of every machine first, then each
//! machine's own under its name. The form is kept here until Save; Reset to defaults only fills
//! in the defaults.

use egui::{Id, ScrollArea, Ui};
use openspindle_ports::RuleSettings;
use openspindle_present::{RuleRowVm, RulesForm, WorkspaceSettingsVm};

use super::{SIDEBAR_FOOTER, SidebarPage, just_opened, sidebar_footer, sidebar_layout, sidebar_page};
use crate::theme::{self, space};
use crate::widgets::{
    self, ButtonSize, ButtonVariant, Control, error_text, field_row, number_entry, set_entry_text,
};
use crate::{Intents, ids};

/// The limit and severity columns.
const LIMIT: f32 = 128.0;
const SEVERITY: f32 = theme::width::CONTROL_S;

/// The form as it is edited, and the settings it started from.
#[derive(Clone)]
struct Form {
    base: RuleSettings,
    draft: RulesForm,
}

fn key() -> Id {
    Id::unique(ids::DIALOG).with("workspace_settings")
}

pub fn show(ui: &mut Ui, vm: &WorkspaceSettingsVm, out: &mut Intents) {
    let id = key();
    if just_opened(ui) {
        ui.data_mut(|d| d.remove::<Form>(id));
    }
    // A form of other settings (the project's changed under it) starts over.
    let mut form =
        ui.data(|d| d.get_temp::<Form>(id)).filter(|form| form.base == vm.settings).unwrap_or_else(|| {
            let draft = RulesForm { settings: vm.settings.clone(), invalid: false };
            let form = Form { base: vm.settings.clone(), draft };
            fill_limits(ui, vm, &form.draft.settings);
            form
        });
    let pages = [SidebarPage { icon: vm.page_icon, label: vm.page }];
    let (_, page_rect) = sidebar_layout(ui, vm.title, &pages, 0);
    let mut main = sidebar_page(ui, page_rect, vm.page);
    page(&mut main, page_rect, vm, &mut form, out);
    ui.data_mut(|d| d.insert_temp(id, form));
}

/// The Design rules page under its heading: the rules, then the footer under a rule with Reset
/// to defaults and Save.
fn page(ui: &mut Ui, page_rect: egui::Rect, vm: &WorkspaceSettingsVm, form: &mut Form, out: &mut Intents) {
    ui.spacing_mut().item_spacing.y = 0.0;
    let footer = SIDEBAR_FOOTER;
    let mut invalid = false;
    ScrollArea::vertical()
        .id_salt(key().with("rules"))
        .max_height((ui.available_height() - footer).max(0.0))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            // The rules, `space::S4` apart.
            ui.spacing_mut().item_spacing.y = space::S4;
            for rule in &vm.rules {
                invalid |= row(ui, vm, rule, form, out);
            }
            for machine in &vm.machines {
                widgets::field_set(ui, &machine.name, None, |ui| {
                    ui.spacing_mut().item_spacing.y = space::S4;
                    for rule in &machine.rules {
                        invalid |= row(ui, vm, rule, form, out);
                    }
                });
            }
        });
    let mut reset = false;
    form.draft.invalid = invalid;
    sidebar_footer(
        ui,
        page_rect,
        |ui| reset = widgets::button(ui, vm.reset.label(), ButtonVariant::Outline).clicked(),
        |ui| {
            let style = (ButtonVariant::Default, ButtonSize::Default);
            widgets::submit_button(ui, &vm.save, &form.draft, style, false, out);
        },
    );
    if reset {
        out.extend(vm.reset.commands().cloned());
        form.draft.settings = vm.defaults.clone();
        fill_limits(ui, vm, &form.draft.settings);
    }
}

/// A rule's row (`Field orientation="horizontal"`): its name with its description as the hint,
/// its limit for a rule with one, its severity, and why the limit is not one under them. Whether
/// the limit is invalid.
fn row(ui: &mut Ui, vm: &WorkspaceSettingsVm, rule: &RuleRowVm, form: &mut Form, out: &mut Intents) -> bool {
    let current = vm.current(&form.draft.settings, &rule.id);
    let mut next = current.clone();
    let mut error = None;
    let id = key().with(&rule.id);
    let columns = match rule.limit {
        Some(_) => LIMIT + space::S2 + SEVERITY,
        None => SEVERITY,
    };
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = space::S2;
        field_row(ui, &rule.label, Some(&rule.description), Control::Fixed(columns), |ui| {
            next.severity = rule.shown;
            let look = widgets::SelectLook { least: SEVERITY, ..Default::default() };
            widgets::select_field(ui, id.with("severity"), &rule.severity, look, out);
            if let Some(limit) = &rule.limit {
                ui.scope(|ui| {
                    ui.set_width(LIMIT);
                    let entry = number_entry(ui, id.with("limit"), limit);
                    next.limit = entry.value;
                    error = limit.take(entry.value).err();
                });
            }
        });
        if let Some(error) = &error {
            error_text(ui, error);
        }
    });
    if next != current {
        form.draft.settings = WorkspaceSettingsVm::with(&form.draft.settings, next);
    }
    error.is_some()
}

/// Puts each rule's limit in its field, as the form starts or is reset.
fn fill_limits(ui: &Ui, vm: &WorkspaceSettingsVm, settings: &RuleSettings) {
    let rules = vm.rules.iter().chain(vm.machines.iter().flat_map(|machine| machine.rules.iter()));
    for rule in rules {
        let Some(limit) = &rule.limit else { continue };
        let value = WorkspaceSettingsVm::setting(settings, &rule.id).and_then(|setting| setting.limit);
        set_entry_text(ui.ctx(), key().with(&rule.id).with("limit"), &limit.text_of(value));
    }
}
