//! The Material editor: the model's own materials and the Materials library's as a tree
//! (`widgets::tree`), beside the fields of the material shown. A colour's swatch opens a colour
//! picker.

use egui::color_picker::color_edit_button_srgb;
use egui::{Align, Id, Layout, Rect, Sense, Ui, UiBuilder, Vec2, pos2};
use openspindle_present::{MaterialEditorVm, MaterialsDialogVm};

use super::header;
use crate::theme::{self, icon, space, stroke};
use crate::widgets::{self, Control, FIELD_GAP};
use crate::{Intents, ids};

/// The lists' width, and the body's height.
const LIST_WIDTH: f32 = 248.0;
const BODY_HEIGHT: f32 = 520.0;
/// The swatch beside the material shown's name.
const TITLE_SWATCH: f32 = icon::XL;

fn key(what: &str) -> Id {
    Id::unique(ids::DIALOG).with(("materials", what))
}

pub fn show(ui: &mut Ui, vm: &MaterialsDialogVm, out: &mut Intents) {
    header(ui, vm.title, None);
    let width = ui.available_width();
    let (body, _) = ui.allocate_exact_size(Vec2::new(width, BODY_HEIGHT), Sense::hover());
    let lists = Rect::from_min_size(body.min, Vec2::new(LIST_WIDTH, BODY_HEIGHT));
    let rule = Rect::from_min_size(
        pos2(lists.right() + space::S3, body.top()),
        Vec2::new(stroke::BORDER, BODY_HEIGHT),
    );
    // The editor's panel pads itself, from the rule.
    let editor = Rect::from_min_max(pos2(rule.right(), body.top()), body.max);
    let t = theme::tokens(ui.ctx());
    ui.painter().rect_filled(rule, 0.0, t.border);
    let mut left = ui.new_child(UiBuilder::new().max_rect(lists).layout(Layout::top_down(Align::Min)));
    widgets::tree(&mut left, key("tree"), &vm.tree, BODY_HEIGHT, out);
    let mut right = ui.new_child(UiBuilder::new().max_rect(editor).layout(Layout::top_down(Align::Min)));
    match &vm.editor {
        Some(editor) => {
            widgets::inspector_panel(&mut right, key("editor"), &editor.title, FIELD_GAP, |ui| {
                material_editor(ui, editor, out)
            });
        }
        None => {
            widgets::empty_vm(&mut right, &vm.empty, out);
        }
    }
}

/// The material shown, under its name in the panel's title bar: its swatch, then its fields.
fn material_editor(ui: &mut Ui, vm: &MaterialEditorVm, out: &mut Intents) {
    let id = key("editor").with(&vm.key);
    let (swatch, _) = ui.allocate_exact_size(Vec2::splat(TITLE_SWATCH), Sense::hover());
    widgets::paint_material_swatch(ui.painter(), swatch, &vm.swatch);
    let control = Control::Half;
    text_row(ui, id.with("name"), &vm.name, control, out);
    colour_row(ui, id.with("colour"), &vm.color, vm.swatch.color, control, out);
    for (key, field) in [
        ("metallic", &vm.metallic),
        ("roughness", &vm.roughness),
        ("opacity", &vm.opacity),
        ("clearcoat", &vm.clearcoat),
        ("clearcoatRoughness", &vm.clearcoat_roughness),
    ] {
        widgets::field_row(ui, &field.label, field.hint.as_deref(), control, |ui| {
            widgets::number_field(ui, id.with(key), field, out)
        });
    }
    colour_row(ui, id.with("emission"), &vm.emission, vm.swatch.emission, control, out);
}

/// `vm`'s text after its label.
fn text_row(ui: &mut Ui, id: Id, vm: &openspindle_present::TextFieldVm, control: Control, out: &mut Intents) {
    widgets::field_row(ui, &vm.label, vm.hint.as_deref(), control, |ui| {
        widgets::commit_text(ui, id, vm, out)
    });
}

/// A colour's swatch, which opens a colour picker, and its `#rrggbb` after its label. A colour
/// picked is kept when the pointer is let go.
fn colour_row(
    ui: &mut Ui,
    id: Id,
    vm: &openspindle_present::TextFieldVm,
    colour: openspindle_ports::Rgb,
    control: Control,
    out: &mut Intents,
) {
    let picked = id.with("picked");
    widgets::field_row(ui, &vm.label, vm.hint.as_deref(), control, |ui| {
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            let mut rgb = ui.data(|d| d.get_temp::<[u8; 3]>(picked)).unwrap_or(colour.0);
            let button = ui.add_enabled_ui(vm.enabled(), |ui| color_edit_button_srgb(ui, &mut rgb)).inner;
            if button.changed() {
                ui.data_mut(|d| d.insert_temp(picked, rgb));
            }
            let released = !ui.input(|i| i.pointer.any_down());
            if released && let Some(rgb) = ui.data(|d| d.get_temp::<[u8; 3]>(picked)) {
                ui.data_mut(|d| d.remove::<[u8; 3]>(picked));
                let [r, g, b] = rgb;
                out.extend(vm.command(&format!("#{r:02x}{g:02x}{b:02x}")));
            }
            widgets::commit_text(ui, id, vm, out);
        });
    });
}
