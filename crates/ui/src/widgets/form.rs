//! Form controls: a text field, a number field (over
//! [`measurement_entry`]) and the entry for a number sent with a button, each from its view
//! model; a checkbox with its label; a field's frame and a
//! read-only field.

use egui::{Align, Color32, FontId, Frame, Id, Key, Layout, RectAlign, Sense, Stroke, StrokeKind, Ui, Vec2};
use openspindle_present::{IconId, NumberFieldVm, TextFieldVm, reason_of};

use super::hint::hint_label;
use super::lucide::paint_lucide;
use super::measurement::{measurement_entry, set_entry_text};
use super::numeric::{EntryResponse, InputLook, entry_key, input};
use crate::Intents;
use crate::theme::{self, Tokens, icon, space, stroke};

/// The text field [`commit_text`] draws, editing `text` as it is typed, as
/// wide as `ui`: for a form that checks what is typed before it is sent.
pub fn text_input(ui: &mut Ui, id: Id, text: &mut String, placeholder: &str) -> egui::Response {
    super::numeric::input(ui, id, text, &super::numeric::InputLook::text(placeholder))
}

/// A field's frame (the input's border and wash) with `padding`
/// inside: a read-only field, a text area.
pub fn field_frame(t: &Tokens, padding: f32) -> Frame {
    Frame::new()
        .fill(t.field_fill())
        .stroke(Stroke::new(stroke::BORDER, t.input))
        .corner_radius(t.radius.md)
        .inner_margin(theme::pad(padding))
}

/// [`readonly_field`] showing `placeholder` muted while `text` is empty.
pub fn readonly_field_or(
    ui: &mut Ui,
    text: &str,
    placeholder: &str,
    font: FontId,
    trailing: impl FnOnce(&mut Ui),
) -> egui::Response {
    match text.is_empty() {
        true => readonly_field_in(ui, placeholder, font, true, trailing),
        false => readonly_field_in(ui, text, font, false, trailing),
    }
}

fn readonly_field_in(
    ui: &mut Ui,
    text: &str,
    font: FontId,
    placeholder: bool,
    trailing: impl FnOnce(&mut Ui),
) -> egui::Response {
    let t = theme::tokens(ui.ctx());
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), theme::CONTROL_HEIGHT), Sense::hover());
    let frame = field_frame(&t, 0.0);
    ui.painter().rect(rect, frame.corner_radius, frame.fill, frame.stroke, StrokeKind::Inside);
    let inner = rect.shrink2(Vec2::new(space::S2, 0.0));
    let mut child =
        ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(Layout::right_to_left(Align::Center)));
    trailing(&mut child);
    child.with_layout(Layout::left_to_right(Align::Center), |ui| {
        let colour = match placeholder {
            true => t.muted_foreground,
            false => t.foreground,
        };
        let rich = egui::RichText::new(text).font(font).color(colour);
        ui.add(egui::Label::new(rich).selectable(!placeholder).truncate());
    });
    response
}

/// Whether the user is done with the field `response`, so what is typed in it is committed: Enter
/// or Tab took its focus, or the pointer was pressed outside it. The press counts when it
/// happens, not when the pointer is released (where egui takes the focus), so the commit is
/// applied before the release lands on the control that was pressed, and a control the commit
/// makes available (a Save that waits for a change) is drawn available when it is released.
/// A press and the release after it commit once.
pub(super) fn leaves(ui: &Ui, response: &egui::Response) -> bool {
    let done = response.id.with("committed on press");
    let typed = response.changed();
    if typed {
        ui.data_mut(|d| d.remove_temp::<bool>(done));
    }
    let pressed_outside = response.has_focus()
        && ui.input(|i| i.pointer.primary_pressed())
        && !ui.rect_contains_pointer(response.rect);
    if pressed_outside {
        ui.data_mut(|d| d.insert_temp(done, true));
        return true;
    }
    if !response.lost_focus() {
        return false;
    }
    let already = ui.data_mut(|d| d.remove_temp::<bool>(done)).unwrap_or(false);
    !already
}

/// `vm`'s number field named `id` (over [`measurement_entry`]): its axis
/// letter, its value as the view model shows it until it is typed over, its unit; disabled with
/// its reason as the tooltip. A committed value (Enter, or the field losing focus) pushes what
/// the view model makes of it; an emptied field commits none, text that is no number nothing.
/// Escape drops what was typed.
pub fn number_field(ui: &mut Ui, id: Id, vm: &NumberFieldVm, out: &mut Intents) -> egui::Response {
    if !ui.memory(|m| m.has_focus(id)) {
        set_entry_text(ui.ctx(), id, &vm.text());
    }
    let entry = field_entry(ui, id, vm);
    let escaped = ui.input(|i| i.key_pressed(Key::Escape));
    if leaves(ui, &entry.response) && !escaped && (entry.value.is_some() || entry.empty) {
        out.extend(vm.commands(entry.value));
    }
    // A typed number it refuses says why while it is being typed.
    if entry.response.has_focus()
        && let Some(value) = entry.value
        && let Err(reason) = vm.take(Some(value))
    {
        super::open_tooltip(&entry.response, &reason, RectAlign::BOTTOM);
    }
    entry.response
}

/// `vm`'s field named `id` for a number sent with a button beside it (its `SubmitVm`): what is
/// typed stays (UI memory) until it is cleared, starting from the view model's value; its
/// placeholder shows while it is empty. Disabled with its reason as the tooltip.
pub fn number_entry(ui: &mut Ui, id: Id, vm: &NumberFieldVm) -> EntryResponse {
    if ui.data(|d| d.get_temp::<String>(entry_key(id))).is_none() {
        set_entry_text(ui.ctx(), id, &vm.text());
    }
    field_entry(ui, id, vm)
}

/// `vm`'s measurement entry named `id`, ended by its unit, enabled as it says, its reason as the
/// tooltip.
fn field_entry(ui: &mut Ui, id: Id, vm: &NumberFieldVm) -> EntryResponse {
    let unit = vm.unit.as_deref();
    let mut entry =
        ui.add_enabled_ui(vm.enabled(), |ui| measurement_entry(ui, id, vm.axis, &vm.placeholder, unit)).inner;
    if let Some(reason) = reason_of(&vm.availability) {
        entry.response = super::tooltip(entry.response, reason, RectAlign::TOP);
    }
    entry
}

/// How a text field looks and behaves beyond its view model.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TextLook {
    /// Its text in the code face (a configuration, a program).
    pub mono: bool,
    /// Several lines in a box [`TEXT_ROWS`] rows tall; Enter starts a line.
    pub multiline: bool,
    /// A name edited in place of the name it shows (a tree row's rename): it takes focus when it
    /// opens, with its whole text selected, so typing replaces it.
    pub inline: bool,
}

/// How many rows tall a multiline text field is.
pub const TEXT_ROWS: usize = 8;

/// `vm`'s text field named `id`, showing its value (its placeholder while it is empty), enabled
/// as it says with its reason as the tooltip; a committed text (Enter, or the field losing focus)
/// pushes what the view model makes of it. Escape drops what was typed.
pub fn commit_text(ui: &mut Ui, id: Id, vm: &TextFieldVm, out: &mut Intents) -> egui::Response {
    commit_text_with(ui, id, vm, TextLook::default(), out)
}

/// [`commit_text`] looking as `look` says.
pub fn commit_text_with(
    ui: &mut Ui,
    id: Id,
    vm: &TextFieldVm,
    look: TextLook,
    out: &mut Intents,
) -> egui::Response {
    let draft = id.with("draft");
    let mut text = ui.data(|d| d.get_temp::<String>(draft)).unwrap_or_else(|| vm.value.clone());
    let mut shape = InputLook::text(&vm.placeholder);
    if look.mono {
        shape = shape.code();
    }
    if look.multiline {
        shape = shape.lines(TEXT_ROWS);
    }
    let mut response = ui.add_enabled_ui(vm.enabled(), |ui| input(ui, id, &mut text, &shape)).inner;
    if look.inline && vm.enabled() && !response.has_focus() && !response.lost_focus() {
        response.request_focus();
        if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), id) {
            let end = egui::text::CCursor::new(text.chars().count());
            state
                .cursor
                .set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), end)));
            state.store(ui.ctx(), id);
        }
    }
    let escaped = ui.input(|i| i.key_pressed(Key::Escape));
    if leaves(ui, &response)
        && !escaped
        && let Some(command) = vm.command(&text)
    {
        out.push(command);
    }
    match response.has_focus() {
        true => {
            ui.data_mut(|d| d.insert_temp(draft, text));
        }
        false => ui.data_mut(|d| d.remove::<String>(draft)),
    }
    if let Some(reason) = reason_of(&vm.availability) {
        response = super::tooltip(response, reason, RectAlign::TOP);
    }
    response
}

/// A text area `rows` rows tall in the code face, editing `text` as it is typed (a configuration
/// being edited until it is saved), scrolling when the text is longer; disabled, it shows the text.
pub fn text_area(ui: &mut Ui, id: Id, text: &mut String, rows: usize, enabled: bool) -> egui::Response {
    let look = InputLook::text("").code().lines(rows);
    ui.add_enabled_ui(enabled, |ui| input(ui, id, text, &look)).inner
}

/// A checkbox (primary with a check when checked) and its
/// label, explained by `hint`; the state a click asks for.
pub fn checkbox_row(
    ui: &mut Ui,
    checked: bool,
    label: &str,
    hint: Option<&str>,
    enabled: bool,
) -> Option<bool> {
    let t = theme::tokens(ui.ctx());
    ui.add_enabled_ui(enabled, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = space::S2;
            let (rect, response) = ui.allocate_exact_size(Vec2::splat(icon::LG), Sense::click());
            response
                .widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, enabled, checked, label));
            // Painted as one shape over the label's row, so egui's fade dims it once.
            paint_checkbox(ui, rect, checked);
            hint_label(ui, label, theme::medium(theme::size::XS), t.foreground, hint);
            (enabled && response.clicked()).then_some(!checked)
        })
        .inner
    })
    .inner
}

/// Paints a checkbox into `rect` (primary with a check when
/// checked).
pub fn paint_checkbox(ui: &Ui, rect: egui::Rect, checked: bool) {
    let t = theme::tokens(ui.ctx());
    if checked {
        ui.painter().rect_filled(rect, t.radius.sm, t.primary);
        paint_lucide(ui.painter(), rect.shrink(space::S0_5), IconId::Check, t.primary_foreground);
    } else {
        let border = Stroke::new(stroke::BORDER, t.input);
        ui.painter().rect(rect, t.radius.sm, Color32::TRANSPARENT, border, StrokeKind::Inside);
    }
}
