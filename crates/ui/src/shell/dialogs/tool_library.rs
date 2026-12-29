//! The tool library: the list of library and catalog tools with its search and filters,
//! the edited tool with its tabs, and choosing one. A dialog without padding: it lays out its own bands from the host's rect, the
//! rules between them running to the frame's edges. Long lists draw only the rows in view.

use egui::{Align, Frame, Id, Layout, Rect, ScrollArea, Sense, Ui, UiBuilder, Vec2, pos2};
use openspindle_present::{
    CuttingPresetsVm, FieldGroupVm, ItemRowVm, TableVm, ToolEditorVm, ToolLibraryVm, ToolTabVm,
};

use super::{footer_row, header_vm};
use crate::theme::{self, CONTROL_HEIGHT, space, stroke};
use crate::widgets::{self, ButtonVariant, Control, SelectLook, action_button, alert_vm};
use crate::{Intents, ids};

/// The list's share of the width (`grid-cols-[42%_1px_…]`).
const LIST_SHARE: f32 = 0.42;
/// The type and shank filters (130 pt each) and the catalog select.
const FILTER: f32 = 130.0;
const CATALOG: f32 = theme::width::CONTROL_M;
/// The feedback's tallest.
const FEEDBACK_HEIGHT: f32 = 144.0;
/// The editor's portrait of the tool.
const PORTRAIT: Vec2 = Vec2::new(96.0, 340.0);

/// Names the dialog's controls: the catalog, type and shank selects, the search, the list, the
/// tabs, the editor's scroll area (salted with the tab), a field (salted with its tab), the
/// preset chosen and whether the import notes show.
const CATALOGS: &str = "tools.catalog";
const KINDS: &str = "tools.kind";
const SHANKS: &str = "tools.shank";
const SEARCH: &str = "tools.search";
const LIST: &str = "tools.list";
const TABS: &str = "tools.tabs";
const EDITOR: &str = "tools.editor";
const FIELD: &str = "tools.field";
const PRESET: &str = "tools.preset";
const NOTES: &str = "tools.importNotes";

fn key(what: &str) -> Id {
    Id::unique(ids::DIALOG).with(what)
}

pub fn show(ui: &mut Ui, vm: &ToolLibraryVm, out: &mut Intents) {
    let whole = ui.max_rect();
    ui.allocate_rect(whole, Sense::hover());
    // The header, the toolbar and what the catalogs or an unsaved tool say, from the top.
    let mut top = ui.new_child(UiBuilder::new().max_rect(whole).layout(Layout::top_down(Align::Min)));
    top.spacing_mut().item_spacing.y = 0.0;
    band(&mut top, space::S5, space::S3, |ui| header_vm(ui, &vm.header, out));
    widgets::separator(&mut top);
    toolbar(&mut top, vm, out);
    widgets::separator(&mut top);
    status(&mut top, vm, out);
    // The footer, and the feedback above it, from the bottom.
    let mut bottom = ui.new_child(UiBuilder::new().max_rect(whole).layout(Layout::bottom_up(Align::Min)));
    bottom.spacing_mut().item_spacing.y = 0.0;
    footer(&mut bottom, vm, out);
    let feedback_top = feedback_band(ui, vm, whole, bottom.min_rect().top(), out);
    // The list and the editor between them, a rule apart.
    let panes = Rect::from_x_y_ranges(whole.x_range(), top.min_rect().bottom()..=feedback_top);
    let list_width = (panes.width() * LIST_SHARE).floor();
    let list_rect = Rect::from_min_size(panes.min, Vec2::new(list_width, panes.height()));
    let t = theme::tokens(ui.ctx());
    let rule = Rect::from_min_size(list_rect.right_top(), Vec2::new(stroke::BORDER, panes.height()));
    ui.painter().rect_filled(rule, 0.0, t.border);
    let editor_rect = Rect::from_min_max(pos2(rule.right(), panes.top()), panes.max);
    let mut list_ui = ui.new_child(UiBuilder::new().max_rect(list_rect).layout(Layout::top_down(Align::Min)));
    list(&mut list_ui, vm, out);
    let mut editor_ui =
        ui.new_child(UiBuilder::new().max_rect(editor_rect).layout(Layout::top_down(Align::Min)));
    editor_ui.spacing_mut().item_spacing.y = 0.0;
    match &vm.editor {
        Some(editor) => editor_panel(&mut editor_ui, editor, out),
        None => {
            widgets::empty_vm(&mut editor_ui, &vm.empty_editor, out);
        }
    }
}

/// A band the width of `ui`, `x` and `y` in from its edges.
fn band<R>(ui: &mut Ui, x: f32, y: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    Frame::new()
        .inner_margin(theme::pad_xy(x, y))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

// ---------------------------------------------------------------------------------------------
// Frame

/// New tool, Import file and Export, and the catalog select at the end.
fn toolbar(ui: &mut Ui, vm: &ToolLibraryVm, out: &mut Intents) {
    band(ui, space::S4, space::S2_5, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = space::S1_5;
            action_button(ui, &vm.new_tool, ButtonVariant::Outline, out);
            action_button(ui, &vm.import, ButtonVariant::Ghost, out);
            action_button(ui, &vm.export, ButtonVariant::Ghost, out);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = space::S2;
                let look = SelectLook { least: CATALOG, ..Default::default() };
                widgets::select_field(ui, key(CATALOGS), &vm.catalogs, look, out);
            });
        });
    });
}

/// "Loading catalogs…", why some catalogs could not be read with Retry, and the
/// unsaved-changes question with Save, Discard and Cancel.
fn status(ui: &mut Ui, vm: &ToolLibraryVm, out: &mut Intents) {
    if let Some(loading) = &vm.catalogs_loading {
        band(ui, space::S4, space::S2, |ui| widgets::busy(ui, loading));
    }
    if let Some(error) = &vm.catalogs_error {
        band(ui, space::S4, space::S2, |ui| alert_vm(ui, error, out));
    }
    if let Some(pending) = &vm.pending {
        band(ui, space::S4, space::S2, |ui| alert_vm(ui, pending, out));
    }
}

/// The feedback's band, ending at `bottom` (the footer's top), as tall as it was the pass before
/// and drawn again at once when that changes; its top.
fn feedback_band(ui: &mut Ui, vm: &ToolLibraryVm, whole: Rect, bottom: f32, out: &mut Intents) -> f32 {
    let id = key(NOTES).with("height");
    let known = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(0.0);
    let band = Rect::from_x_y_ranges(whole.x_range(), (bottom - known)..=bottom);
    let mut child = ui.new_child(UiBuilder::new().max_rect(band).layout(Layout::top_down(Align::Min)));
    child.spacing_mut().item_spacing.y = 0.0;
    feedback(&mut child, vm, out);
    let height = child.min_rect().height();
    if height != known {
        ui.data_mut(|d| d.insert_temp(id, height));
        ui.ctx().request_discard("tool library feedback");
    }
    band.top()
}

/// Import or export failures and the latest import's notes, between the panes and the footer
/// (at most `FEEDBACK_HEIGHT` high).
fn feedback(ui: &mut Ui, vm: &ToolLibraryVm, out: &mut Intents) {
    if vm.errors.is_none() && vm.import_notes.is_empty() {
        return;
    }
    band(ui, space::S4, space::S2, |ui| {
        ScrollArea::vertical().id_salt(key(NOTES).with("feedback")).max_height(FEEDBACK_HEIGHT).show(
            ui,
            |ui| {
                ui.spacing_mut().item_spacing.y = space::S2;
                if let Some(errors) = &vm.errors {
                    alert_vm(ui, errors, out);
                }
                if !vm.import_notes.is_empty() {
                    let open_id = key(NOTES);
                    let open = ui.data(|d| d.get_temp::<bool>(open_id)).unwrap_or(false);
                    if widgets::disclosure(ui, open_id.with("notes"), &vm.notes_label, open).clicked() {
                        ui.data_mut(|d| d.insert_temp(open_id, !open));
                    }
                    if open {
                        widgets::bullet_list(ui, vm.import_notes.iter().map(String::as_str));
                    }
                }
            },
        );
    });
}

/// What the library did last, then Save changes and Use tool.
fn footer(ui: &mut Ui, vm: &ToolLibraryVm, out: &mut Intents) {
    band(ui, space::S4, space::S3, |ui| {
        footer_row(
            ui,
            |ui| match (&vm.busy, &vm.status) {
                (Some(busy), _) => {
                    widgets::busy(ui, busy);
                }
                (None, Some(status)) => {
                    widgets::status_text(ui, status);
                }
                (None, None) => {}
            },
            |ui| {
                if let Some(use_tool) = &vm.use_tool {
                    action_button(ui, use_tool, ButtonVariant::Default, out);
                }
                action_button(ui, &vm.save, ButtonVariant::Outline, out);
            },
        );
    });
}

// ---------------------------------------------------------------------------------------------
// The list

/// The search and filters, the table, and under a rule how many show with Undo delete.
fn list(ui: &mut Ui, vm: &ToolLibraryVm, out: &mut Intents) {
    ui.spacing_mut().item_spacing.y = 0.0;
    band(ui, space::S3, space::S3, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = space::S2;
            let search = ui.available_width() - 2.0 * (FILTER + space::S2);
            ui.allocate_ui_with_layout(
                Vec2::new(search, CONTROL_HEIGHT),
                Layout::left_to_right(Align::Center),
                |ui| {
                    widgets::search_text(ui, key(SEARCH), &vm.search, out);
                },
            );
            let look = SelectLook { least: FILTER, ..Default::default() };
            widgets::select_field(ui, key(KINDS), &vm.kinds, look, out);
            let numeric = SelectLook { numeric: true, ..look };
            widgets::select_field(ui, key(SHANKS), &vm.shanks, numeric, out);
        });
    });
    let rest = ui.available_rect_before_wrap();
    let mut bottom = ui.new_child(UiBuilder::new().max_rect(rest).layout(Layout::bottom_up(Align::Min)));
    bottom.spacing_mut().item_spacing.y = 0.0;
    if let Some(undo) = &vm.undo_delete {
        band(&mut bottom, space::S3, space::S2, |ui| {
            ui.horizontal(|ui| {
                ui.set_min_height(CONTROL_HEIGHT);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    action_button(ui, undo, ButtonVariant::Ghost, out);
                });
            });
        });
        widgets::separator(&mut bottom);
    }
    let table = Rect::from_min_max(rest.min, pos2(rest.right(), bottom.min_rect().top()));
    let mut table_ui = ui.new_child(UiBuilder::new().max_rect(table).layout(Layout::top_down(Align::Min)));
    table_ui.spacing_mut().item_spacing.y = 0.0;
    if let Some(empty) = &vm.empty {
        widgets::empty_vm(&mut table_ui, empty, out);
        return;
    }
    let head = TableVm { columns: vm.columns.clone(), rows: Vec::new() };
    widgets::virtual_table(&mut table_ui, key(LIST), &head, vm.rows.len(), |n| vm.rows.row(n), out);
}

// ---------------------------------------------------------------------------------------------
// The editor

/// The edited tool's name as the title, its tabs, and the active tab's fields beside the
/// tool's portrait, scrolling.
fn editor_panel(ui: &mut Ui, vm: &ToolEditorVm, out: &mut Intents) {
    widgets::title_bar(ui, &vm.title);
    band(ui, space::S3, 0.0, |ui| widgets::action_tabs(ui, key(TABS), &vm.tabs, false, out));
    ScrollArea::vertical().id_salt(key(EDITOR).with(vm.tab)).auto_shrink([false, false]).show(ui, |ui| {
        band(ui, space::S5, space::S5, |ui| {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = space::S5;
                let form = ui.available_width() - PORTRAIT.x - space::S5;
                ui.allocate_ui_with_layout(Vec2::new(form, 0.0), Layout::top_down(Align::Min), |ui| {
                    ui.set_width(form);
                    ui.spacing_mut().item_spacing.y = widgets::FIELD_GAP;
                    widgets::gated_ui(ui, &vm.editable, |ui| tab_content(ui, vm, out));
                });
                let (rect, _) = ui.allocate_exact_size(PORTRAIT, Sense::hover());
                if let Some(picture) = &vm.picture {
                    widgets::paint_tool(ui.painter(), rect, picture, widgets::ToolFrame::Whole);
                }
            });
        });
    });
}

fn tab_content(ui: &mut Ui, vm: &ToolEditorVm, out: &mut Intents) {
    let id = key(FIELD).with(vm.tab);
    match &vm.content {
        ToolTabVm::Groups(groups) => {
            let control = control_of(ui, groups);
            widgets::field_groups(ui, id, groups, control, out);
        }
        ToolTabVm::Presets(presets) => presets_tab(ui, id, presets, out),
        ToolTabVm::Empty(empty) => {
            widgets::empty_vm(ui, empty, out);
        }
    }
}

/// The controls' width in the groups' rows: what the widest label leaves, so the controls line
/// up.
fn control_of(ui: &Ui, groups: &[FieldGroupVm]) -> Control {
    let total = ui.available_width();
    let labels: Vec<&str> = groups.iter().flat_map(|g| &g.fields).map(|f| f.label()).collect();
    let label = widgets::label_column(ui, &labels, total);
    Control::Fixed((total - label - space::S2).max(0.0))
}

/// The presets under their group row with Add at its end, each a row with Duplicate and Delete on
/// its hover and in its menu, then the fields of the one chosen.
fn presets_tab(ui: &mut Ui, id: Id, vm: &CuttingPresetsVm, out: &mut Intents) {
    let chosen_id = key(PRESET);
    let chosen = ui.data(|d| d.get_temp::<String>(chosen_id));
    let index = chosen.and_then(|chosen| vm.rows.iter().position(|row| row.id == chosen)).unwrap_or(0);
    let control = control_of(ui, &vm.fields);
    widgets::field_group(ui, id.with("heading"), &vm.heading, control, out);
    if let Some(empty) = &vm.empty {
        widgets::empty_vm(ui, empty, out);
        return;
    }
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for (position, row) in vm.rows.iter().enumerate() {
            let shown = ItemRowVm { selected: position == index, ..row.clone() };
            let response = widgets::item_row(ui, &shown, out);
            // A row of a catalog's tool has no menu to click.
            let clicked = match row.menu.is_empty() {
                true => ui.interact(response.rect, id.with(&row.id), Sense::click()).clicked(),
                false => response.clicked(),
            };
            if clicked {
                ui.data_mut(|d| d.insert_temp(chosen_id, row.id.clone()));
            }
        }
    });
    if let Some(fields) = vm.fields.get(index) {
        let preset = vm.rows.get(index).map_or("", |row| row.id.as_str());
        widgets::field_group(ui, id.with(preset), fields, control, out);
    }
}
