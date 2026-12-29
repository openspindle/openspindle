//! The Jog card (P07): the XY pad, the Z pad, and beside them the step, the speed, Go to and
//! Home and Keyboard Jogging are pad buttons.

use egui::{Align, Align2, Id, Layout, Rect, RectAlign, Sense, Ui, UiBuilder, Vec2};
use openspindle_ports::Axis;
use openspindle_present::{ActionVm, JogKey, JogVm};

use crate::theme::{self, CONTROL_HEIGHT, space};
use crate::widgets::{
    self, ButtonSize, ButtonVariant, CardSize, Control, ToggleGroupStyle, action_button_sized, button_width,
    card, card_header, field_label, field_row, label_column, paint_button_frame, toggle_group_width,
};
use crate::{Intents, ids};

/// The pads' buttons and the gap between them.
const PAD_SIZE: ButtonSize = ButtonSize::Pad;
const PAD: f32 = PAD_SIZE.height();
const PAD_GAP: f32 = space::S1;
/// The gap between the XY pad, the Z pad and the fields.
const GAP: f32 = space::S4;
/// The pad's column for Z: beside the XY pad's three.
const Z_COLUMN: u8 = 3;
/// The fields' least width and the gap between them.
const FIELDS_MIN: f32 = 224.0;
const FIELDS_GAP: f32 = space::S3;
/// Go to's buttons and how many stand in a row once they wrap.
const GO_TO_SIZE: ButtonSize = ButtonSize::Sm;
const GO_TO_WRAPPED: usize = 3;

pub fn show(ui: &mut Ui, vm: &JogVm, out: &mut Intents) {
    card(ui, CardSize::Small, |ui| {
        card_header(ui, &vm.header, out);
        contents(ui, vm, out);
    });
}

/// The card's contents, without its frame (the flow panel draws them in its own).
pub(crate) fn body(ui: &mut Ui, vm: &JogVm, out: &mut Intents) {
    card_header(ui, &vm.header, out);
    contents(ui, vm, out);
}

fn contents(ui: &mut Ui, vm: &JogVm, out: &mut Intents) {
    if vm.keys.on == Some(true) {
        key_jogs(ui, vm, out);
    }
    let go_to = vm.go_to();

    // `flex flex-wrap items-center gap-4`: the pads, then the fields beside them while they
    // fit (their least width, or what their rows need if more), else under them.
    let pads = Vec2::new(column_x(Z_COLUMN) + PAD, cell(3) - PAD_GAP);
    let width = ui.available_width();
    let label_width = label_column(ui, &[vm.step_label, &vm.speed.label, vm.go_to_label], width);
    let beside = width >= pads.x + GAP + fields_least(ui, vm, &go_to, label_width);
    let fields_width = match beside {
        true => width - pads.x - GAP,
        false => width,
    };
    // Go to's buttons wrap into rows of three where they don't fit side by side.
    let control_width = fields_width - label_width - space::S2;
    let per_row = match go_to_natural(ui, &go_to) > control_width {
        true => GO_TO_WRAPPED,
        false => go_to.len().max(1),
    };
    let rows = go_to.len().div_ceil(per_row).max(1) as f32;
    let go_to_height = (rows * GO_TO_SIZE.height() + (rows - 1.0) * PAD_GAP).max(CONTROL_HEIGHT);
    let fields_height = 2.0 * CONTROL_HEIGHT + go_to_height + 2.0 * FIELDS_GAP;
    let height = match beside {
        true => pads.y.max(fields_height),
        false => pads.y + GAP + fields_height,
    };
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let pads_at = match beside {
        true => rect.min + Vec2::new(0.0, (height - pads.y) / 2.0),
        false => rect.min,
    };
    jog_pads(ui, pads_at, vm, out);
    let fields_at = match beside {
        true => rect.min + Vec2::new(pads.x + GAP, (height - fields_height) / 2.0),
        false => rect.min + Vec2::new(0.0, pads.y + GAP),
    };
    let fields = Rect::from_min_size(fields_at, Vec2::new(fields_width, fields_height));
    ui.scope_builder(UiBuilder::new().max_rect(fields), |ui| {
        ui.spacing_mut().item_spacing.y = FIELDS_GAP;
        let label_only = Control::Fixed(control_width);
        field_row(ui, vm.step_label, None, label_only, |ui| {
            // The choices read from the start, though the row's control stands at its end.
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                widgets::action_toggle_group(ui, &vm.steps, step_style().fill(true), out);
            });
        });
        let speed = &vm.speed;
        field_row(ui, &speed.label, speed.hint.as_deref(), label_only, |ui| {
            let width = ui.available_width();
            widgets::action_select_in(ui, Id::unique(ids::JOG_SPEED), None, speed, width, true, out);
        });
        go_to_row(ui, (vm.go_to_label, label_width), &go_to, per_row, go_to_height, out);
    });
}

/// The step choices' look (`ToggleGroup variant="outline" font-mono`).
fn step_style() -> ToggleGroupStyle {
    ToggleGroupStyle::outline().mono(true)
}

/// The fields' least width: `FIELDS_MIN`, or what the step choices or the Go to buttons need side
/// by side at their natural widths if that is more (no button narrower than its text).
fn fields_least(ui: &Ui, vm: &JogVm, go_to: &[ActionVm], label_width: f32) -> f32 {
    let labels = vm.steps.options.iter().map(|step| step.action.label());
    let steps = toggle_group_width(ui, labels, step_style());
    (label_width + space::S2 + steps.max(go_to_natural(ui, go_to))).max(FIELDS_MIN)
}

/// What the Go to buttons need side by side at their natural widths, `PAD_GAP` apart.
fn go_to_natural(ui: &Ui, go_to: &[ActionVm]) -> f32 {
    let widths: f32 = go_to
        .iter()
        .map(|action| {
            button_width(ui, action.label(), action.icon().is_some() || action.pending(), GO_TO_SIZE)
        })
        .sum();
    widths + PAD_GAP * go_to.len().saturating_sub(1) as f32
}

/// Go to: its label in the labels' column (`label`, `width` wide), then its buttons sharing the
/// rest (`flex-1` each), `per_row` in a row, `height` tall in all.
fn go_to_row(
    ui: &mut Ui,
    (label, width): (&str, f32),
    go_to: &[ActionVm],
    per_row: usize,
    height: f32,
    out: &mut Intents,
) {
    let row = Vec2::new(ui.available_width(), height);
    ui.allocate_ui_with_layout(row, Layout::left_to_right(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = space::S2;
        ui.scope(|ui| {
            ui.set_width(width);
            field_label(ui, label, None);
        });
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(PAD_GAP);
            let count = per_row as f32;
            let each = (ui.available_width() - (count - 1.0) * PAD_GAP) / count;
            for buttons in go_to.chunks(per_row) {
                ui.horizontal(|ui| {
                    for action in buttons {
                        action_button_sized(ui, action, ButtonVariant::Outline, GO_TO_SIZE, each, out);
                    }
                });
            }
        });
    });
}

/// While keyboard jogging is on and no field has the keys: an arrow key or Page Up/Down jogs as
/// the pad button in its place does, once per press, never on the key's repeat.
fn key_jogs(ui: &Ui, vm: &JogVm, out: &mut Intents) {
    use egui::{Event, Key};
    if ui.ctx().egui_wants_keyboard_input() {
        return;
    }
    let jog_key = |key: Key| match key {
        Key::ArrowUp => Some(JogKey::Up),
        Key::ArrowDown => Some(JogKey::Down),
        Key::ArrowLeft => Some(JogKey::Left),
        Key::ArrowRight => Some(JogKey::Right),
        Key::PageUp => Some(JogKey::ZUp),
        Key::PageDown => Some(JogKey::ZDown),
        _ => None,
    };
    let pressed: Vec<JogKey> = ui.input(|i| {
        i.events
            .iter()
            .filter_map(|event| match event {
                Event::Key { key, pressed: true, repeat: false, modifiers, .. }
                    if !modifiers.command && !modifiers.alt && !modifiers.ctrl =>
                {
                    jog_key(*key)
                }
                _ => None,
            })
            .collect()
    });
    for key in pressed {
        if let Some(button) = vm.button(key).filter(|button| button.action.enabled()) {
            out.extend(button.action.commands().cloned());
        }
    }
}

/// A button's cell in the pads: rows from the top, the XY pad's columns, then Z's.
fn cell_of(key: JogKey) -> (u8, u8) {
    match key {
        JogKey::Up => (0, 1),
        JogKey::Down => (2, 1),
        JogKey::Left => (1, 0),
        JogKey::Right => (1, 2),
        JogKey::ZUp => (0, Z_COLUMN),
        JogKey::ZDown => (2, Z_COLUMN),
    }
}

/// Home's cell, beside Y−, and Keyboard Jogging's, between X−, X+, Y− and Y+.
const HOME_CELL: (u8, u8) = (0, 0);
const KEYS_CELL: (u8, u8) = (1, 1);

/// A pad cell's offset from the pad's start, rows or X/Y columns.
fn cell(n: u8) -> f32 {
    f32::from(n) * (PAD + PAD_GAP)
}

/// A column's offset: the Z pad stands `GAP` from the XY pad.
fn column_x(column: u8) -> f32 {
    match column >= Z_COLUMN {
        true => cell(Z_COLUMN) - PAD_GAP + GAP + cell(column - Z_COLUMN),
        false => cell(column),
    }
}

/// The XY and Z pads from `at`: each jog button in its place (the machine decides where Y+ is).
/// Faded as disabled controls while jogging is off.
fn jog_pads(ui: &mut Ui, at: egui::Pos2, vm: &JogVm, out: &mut Intents) {
    let rect_of = |(row, column): (u8, u8)| {
        Rect::from_min_size(at + Vec2::new(column_x(column), cell(row)), Vec2::splat(PAD))
    };
    // The pads are placed by rect, not laid out: their scopes take no room or gaps of their own.
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        for button in &vm.buttons {
            ui.add_enabled_ui(button.action.enabled(), |ui| {
                let content = PadContent::Text(button.axis);
                let id = Id::unique(ids::JOG_BUTTON).with(button.key);
                pad_button(ui, id, rect_of(cell_of(button.key)), (&button.action, content, false), out);
            });
        }
        // Home beside Y−, Keyboard Jogging between the four.
        let keys = (&vm.keys.action, PadContent::Icon, vm.keys.on == Some(true));
        for (cell, id, button) in
            [(HOME_CELL, "home", (&vm.home, PadContent::Icon, false)), (KEYS_CELL, "keys", keys)]
        {
            let id = Id::unique(ids::JOG_BUTTON).with(id);
            ui.add_enabled_ui(button.0.enabled(), |ui| pad_button(ui, id, rect_of(cell), button, out));
        }
    });
}

/// What a pad button shows: its label in its axis's colour, or its action's icon.
#[derive(Clone, Copy)]
enum PadContent {
    Text(Axis),
    Icon,
}

/// A pad button at `rect` (an outline button, the primary one while `pressed`): a jog at the chosen
/// step and speed, Home, or the Keyboard Jogging toggle.
fn pad_button(
    ui: &mut Ui,
    id: Id,
    rect: Rect,
    (action, content, pressed): (&ActionVm, PadContent, bool),
    out: &mut Intents,
) {
    let t = theme::tokens(ui.ctx());
    let response = ui.interact(rect, id, Sense::click());
    let enabled = ui.is_enabled();
    response.widget_info(|| match pressed {
        true => egui::WidgetInfo::selected(egui::Role::Button, enabled, pressed, action.icon_tip()),
        false => egui::WidgetInfo::labeled(egui::Role::Button, enabled, action.icon_tip()),
    });
    let (variant, foreground) = match pressed {
        true => (ButtonVariant::Default, t.primary_foreground),
        false => (ButtonVariant::Outline, t.foreground),
    };
    let nudge = paint_button_frame(ui, &response, variant, rect, PAD_SIZE);
    match (content, action.icon()) {
        (PadContent::Text(axis), _) => {
            ui.painter().text(
                rect.center() + nudge,
                Align2::CENTER_CENTER,
                action.label(),
                theme::medium(theme::size::SM),
                t.axis(axis),
            );
        }
        (PadContent::Icon, Some(icon)) => {
            let at = Rect::from_center_size(rect.center() + nudge, Vec2::splat(theme::icon::LG));
            widgets::paint_lucide(ui.painter(), at, icon, foreground);
        }
        (PadContent::Icon, None) => {}
    }
    if response.clicked() {
        out.extend(action.commands().cloned());
    }
    widgets::tooltip(response, action.icon_tip(), RectAlign::TOP);
}
