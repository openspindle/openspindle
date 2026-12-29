//! Labelled controls (the label medium, at `size::XS`) and groups of them under a legend. What a
//! field means goes in its label's hint (a tooltip on the dotted label), never in a paragraph
//! under it.

use egui::{Align, Id, InnerResponse, Layout, Ui, Vec2};
use openspindle_present::{ActionVm, FieldGroupVm, FieldKindVm, FieldVm, IconId};

use super::button::ButtonVariant;
use super::form::{TEXT_ROWS, TextLook, commit_text_with};
use super::hint::hint_label;
use super::lucide::lucide;
use super::panel::{FIELD_GAP, GROUP_GAP};
use crate::Intents;
use crate::theme::{self, CONTROL_HEIGHT, ControlSize, icon, line, space, width};

/// A field's label, explained by `hint`.
pub fn field_label(ui: &mut Ui, text: &str, hint: Option<&str>) -> egui::Response {
    let t = theme::tokens(ui.ctx());
    hint_label(ui, text, theme::medium(theme::size::XS), t.foreground, hint)
}

/// How wide a row's control is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Control {
    /// The rest of the row after the label column.
    Fill,
    /// Half the row (two fields side by side share a row this way).
    Half,
    /// A fixed width, at the row's end.
    Fixed(f32),
}

/// A row a control high: the label (explained by `hint`) at its start, the control at its end as
/// wide as `control` says. The label column is [`width::LABEL_COLUMN`] for a filling control.
pub fn field_row<R>(
    ui: &mut Ui,
    text: &str,
    hint: Option<&str>,
    control: Control,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> InnerResponse<R> {
    field_row_of(ui, CONTROL_HEIGHT, text, hint, control, add_contents)
}

/// [`field_row`] `height` tall: a line high for a control no taller than its label (a checkbox).
pub fn field_row_of<R>(
    ui: &mut Ui,
    height: f32,
    text: &str,
    hint: Option<&str>,
    control: Control,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> InnerResponse<R> {
    aligned_row(ui, Align::Center, height, text, hint, control, add_contents)
}

/// A row `height` tall whose label and control sit at `align` (the top, for a text area).
fn aligned_row<R>(
    ui: &mut Ui,
    align: Align,
    height: f32,
    text: &str,
    hint: Option<&str>,
    control: Control,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> InnerResponse<R> {
    let row = Vec2::new(ui.available_width(), height);
    ui.allocate_ui_with_layout(row, Layout::left_to_right(align), |ui| {
        ui.spacing_mut().item_spacing.x = space::S2;
        let total = ui.available_width();
        let control_width = match control {
            Control::Fill => total - label_column(ui, &[text], total) - space::S2,
            Control::Half => (total - space::S2) / 2.0,
            Control::Fixed(w) => w,
        };
        ui.scope(|ui| {
            ui.set_width(total - control_width - space::S2);
            field_label(ui, text, hint);
        });
        ui.with_layout(Layout::right_to_left(align), |ui| {
            ui.set_width(control_width);
            add_contents(ui)
        })
        .inner
    })
}

/// The icon buttons that go with a control (`end`: a Pick's crosshair, an Undo), from the row's
/// end in order, so the control takes what they leave. Call it first in a right-to-left control.
pub fn end_buttons(ui: &mut Ui, end: &[ActionVm], out: &mut Intents) {
    for action in end.iter().rev() {
        if let Some(icon) = action.icon() {
            super::action_icon_button(ui, icon, action, ButtonVariant::Ghost, ControlSize::Sm, out);
        }
    }
}

/// [`field_row`] whose control is followed by the icon buttons `end`; `add_contents` draws the
/// control in the room they leave.
pub fn field_row_with<R>(
    ui: &mut Ui,
    text: &str,
    hint: Option<&str>,
    control: Control,
    end: &[ActionVm],
    out: &mut Intents,
    add_contents: impl FnOnce(&mut Ui, &mut Intents) -> R,
) -> InnerResponse<R> {
    field_row(ui, text, hint, control, |ui| {
        end_buttons(ui, end, out);
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| add_contents(ui, out)).inner
    })
}

/// A read-only or self-drawn row with `end` after it.
fn beside_end(ui: &mut Ui, end: &[ActionVm], out: &mut Intents, add: impl FnOnce(&mut Ui, &mut Intents)) {
    if end.is_empty() {
        return add(ui, out);
    }
    let row = Vec2::new(ui.available_width(), CONTROL_HEIGHT);
    ui.allocate_ui_with_layout(row, Layout::right_to_left(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = space::S2;
        end_buttons(ui, end, out);
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| add(ui, out));
    });
}

/// `vm`'s row named `id`: its label at the start, explained by its hint, its control after it
/// as wide as `control` says, then its `end` buttons. What it holds decides the control. A
/// number along axes is one row each; for two side by side use [`axes_field`](super::axes_field).
pub fn field_vm(ui: &mut Ui, id: Id, vm: &FieldVm, control: Control, out: &mut Intents) {
    let (label, hint, end) = (vm.label(), vm.hint(), vm.end.as_slice());
    match &vm.kind {
        FieldKindVm::Text(field) if field.live() => {
            field_row_with(ui, label, hint, control, end, out, |ui, out| {
                super::search_text(ui, id, field, out);
            });
        }
        FieldKindVm::Text(field) => {
            field_row_with(ui, label, hint, control, end, out, |ui, out| {
                commit_text_with(ui, id, field, TextLook::default(), out);
            });
        }
        FieldKindVm::TextArea { field, code } => {
            let height = TEXT_ROWS as f32 * line::XS_RELAXED + 2.0 * space::S1_5;
            let look = TextLook { mono: *code, multiline: true, inline: false };
            aligned_row(ui, Align::Min, height, label, hint, control, |ui| {
                end_buttons(ui, end, out);
                ui.with_layout(Layout::left_to_right(Align::Min), |ui| {
                    commit_text_with(ui, id, field, look, out);
                });
            });
        }
        FieldKindVm::Number(field) => {
            field_row_with(ui, label, hint, control, end, out, |ui, out| {
                super::number_field(ui, id, field, out);
            });
        }
        FieldKindVm::Axes(axes) => super::axes_field(ui, id, axes, super::AxesLayout::Rows, end, out),
        FieldKindVm::Select(select) => {
            field_row_with(ui, label, hint, control, end, out, |ui, out| {
                let least = ui.available_width();
                let look = super::SelectLook { least, ..Default::default() };
                super::select_field(ui, id, select, look, out);
            });
        }
        FieldKindVm::Check(toggle) => beside_end(ui, end, out, |ui, out| super::check_field(ui, toggle, out)),
        FieldKindVm::Switch(toggle) => {
            beside_end(ui, end, out, |ui, out| {
                super::toggle_row(ui, toggle, out);
            });
        }
        FieldKindVm::Checks(checks) => {
            beside_end(ui, end, out, |ui, out| super::check_list(ui, id, checks, out))
        }
        FieldKindVm::Action { action, .. } => {
            field_row(ui, label, hint, control, |ui| {
                end_buttons(ui, end, out);
                super::action_button(ui, action, ButtonVariant::Outline, out);
            });
        }
        FieldKindVm::Reading(reading) => beside_end(ui, end, out, |ui, _| {
            super::reading(ui, reading);
        }),
        FieldKindVm::Xyz(xyz) => beside_end(ui, end, out, |ui, _| {
            super::xyz_row(ui, xyz);
        }),
        FieldKindVm::Tool { card, .. } => {
            field_row_with(ui, label, hint, control, end, out, |ui, out| super::tool_card(ui, card, out));
        }
    }
}

/// `vm`'s group named `id`: its legend (led by its icon, explained by its hint, its `actions` at
/// the end) over its fields, which are [`FIELD_GAP`] apart. A group without a legend is its
/// fields.
pub fn field_group(ui: &mut Ui, id: Id, vm: &FieldGroupVm, control: Control, out: &mut Intents) {
    let control = lined_up(ui, std::slice::from_ref(vm), control);
    group_rows(ui, id, vm, control, out);
}

/// A filling control as wide as the rows of `groups` leave after one label column for all their
/// labels (`label_column`), so their controls start at one place; any other as it is.
fn lined_up(ui: &Ui, groups: &[FieldGroupVm], control: Control) -> Control {
    if control != Control::Fill {
        return control;
    }
    let labels: Vec<&str> = groups.iter().flat_map(|group| group.fields.iter().map(FieldVm::label)).collect();
    let total = ui.available_width();
    Control::Fixed(total - label_column(ui, &labels, total) - space::S2)
}

/// `vm`'s legend and rows, each control as `control` says.
fn group_rows(ui: &mut Ui, id: Id, vm: &FieldGroupVm, control: Control, out: &mut Intents) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = FIELD_GAP;
        if let Some(text) = &vm.legend {
            legend_row(ui, vm, text, out);
        }
        for (n, field) in vm.fields.iter().enumerate() {
            field_vm(ui, id.with(n), field, control, out);
        }
    });
}

/// `groups` one under the other, [`GROUP_GAP`] apart, their controls starting at one place.
pub fn field_groups(ui: &mut Ui, id: Id, groups: &[FieldGroupVm], control: Control, out: &mut Intents) {
    let control = lined_up(ui, groups, control);
    for (n, group) in groups.iter().enumerate() {
        if n > 0 {
            ui.add_space(GROUP_GAP - ui.spacing().item_spacing.y);
        }
        group_rows(ui, id.with(n), group, control, out);
    }
}

/// A group's legend with its actions at the end.
fn legend_row(ui: &mut Ui, vm: &FieldGroupVm, text: &str, out: &mut Intents) {
    if vm.actions.is_empty() {
        legend(ui, vm.icon, text, vm.hint.as_deref());
        return;
    }
    let row = Vec2::new(ui.available_width(), CONTROL_HEIGHT);
    ui.allocate_ui_with_layout(row, Layout::left_to_right(Align::Center), |ui| {
        legend(ui, vm.icon, text, vm.hint.as_deref());
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| end_buttons(ui, &vm.actions, out));
    });
}

/// The label column of rows `total` wide: [`width::LABEL_COLUMN`], or what the longest of `texts`
/// needs when that is more (at most half the row), so a long label never runs under its control.
/// Rows that stand one under the other pass all their labels, so their controls line up.
pub fn label_column(ui: &Ui, texts: &[&str], total: f32) -> f32 {
    let t = theme::tokens(ui.ctx());
    let widest = texts
        .iter()
        .map(|text| {
            ui.painter()
                .layout_no_wrap((*text).to_owned(), theme::medium(theme::size::XS), t.foreground)
                .size()
                .x
        })
        .fold(0.0_f32, f32::max);
    width::LABEL_COLUMN.max(widest.ceil()).min(total / 2.0)
}

/// A group's legend (medium, at `size::SM`), led by `icon` when it has one and
/// explained by `hint`.
pub fn legend(ui: &mut Ui, icon_id: Option<IconId>, text: &str, hint: Option<&str>) -> egui::Response {
    let t = theme::tokens(ui.ctx());
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = space::S2;
        if let Some(icon_id) = icon_id {
            lucide(ui, icon_id, icon::LG, t.foreground);
        }
        hint_label(ui, text, theme::medium(theme::size::SM), t.foreground, hint);
    })
    .response
}

/// A group of fields (`space::S3` apart) under its legend.
pub fn field_set<R>(
    ui: &mut Ui,
    text: &str,
    hint: Option<&str>,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> InnerResponse<R> {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = space::S3;
        legend(ui, None, text, hint);
        add_contents(ui)
    })
}
