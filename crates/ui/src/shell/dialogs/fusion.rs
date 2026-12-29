//! The Autodesk Fusion dialog, which connects: installing OpenSpindle's add-in in Fusion and how
//! to set up the connection, with why the app cannot listen; while the add-in asks to connect,
//! the six-digit code it shows. The code typed stays in UI memory while the dialog is open and
//! goes only into the Connect command.

use egui::{Id, Rect, Sense, Stroke, StrokeKind, TextEdit, Ui, Vec2};
use openspindle_present::{FusionFaceVm, FusionPairingVm, FusionSetupVm, FusionVm, IconId};

use super::{footer_row, header_vm, just_opened};
use crate::theme::{self, CONTROL_HEIGHT, icon, space, stroke};
use crate::widgets::{
    self, ButtonSize, ButtonVariant, action_button, alert_vm, error_text, separator, submit_button,
};
use crate::{Intents, ids};

/// A code slot, the separator's icon and the gap around it.
const SLOT: f32 = CONTROL_HEIGHT;
const SEPARATOR: f32 = icon::LG;
const SEPARATOR_GAP: f32 = space::S2;
/// The code's width: its six slots and the separator with its gaps.
const CODE_WIDTH: f32 = SLOT * FusionPairingVm::CODE_LENGTH as f32 + 2.0 * SEPARATOR_GAP + SEPARATOR;

/// What the dialog keeps between frames while it is open.
#[derive(Clone, Debug, Default)]
struct Memory {
    /// The code typed, for the request it was typed for.
    code: String,
    request: Option<String>,
}

fn memory_id() -> Id {
    Id::unique(ids::DIALOG).with("fusion")
}

pub fn show(ui: &mut Ui, vm: &FusionVm, out: &mut Intents) {
    if just_opened(ui) {
        ui.data_mut(|d| d.remove::<Memory>(memory_id()));
    }
    let mut memory: Memory = ui.data(|d| d.get_temp(memory_id())).unwrap_or_default();
    header_vm(ui, &vm.header, out);
    match &vm.face {
        FusionFaceVm::Setup(setup) => setup_face(ui, setup, out),
        FusionFaceVm::Pairing(pairing) => pairing_face(ui, pairing, &mut memory, out),
    }
    if !matches!(vm.face, FusionFaceVm::Pairing(_)) {
        memory.code.clear();
        memory.request = None;
    }
    ui.data_mut(|d| d.insert_temp(memory_id(), memory));
}

/// Not connected: the add-in's row, the Empty, and why the app cannot listen.
fn setup_face(ui: &mut Ui, vm: &FusionSetupVm, out: &mut Intents) {
    widgets::install_row(ui, &vm.add_in, out);
    separator(ui);
    widgets::empty_vm(ui, &vm.empty, out);
    if let Some(error) = &vm.error {
        alert_vm(ui, error, out);
    }
}

/// The add-in asks to connect: the code it shows, in six slots, then Cancel and Connect.
fn pairing_face(ui: &mut Ui, vm: &FusionPairingVm, memory: &mut Memory, out: &mut Intents) {
    if memory.request.as_ref() != Some(&vm.request_id) {
        memory.request = Some(vm.request_id.clone());
        memory.code.clear();
    }
    widgets::field_row(ui, vm.label, Some(vm.hint), widgets::Control::Fixed(CODE_WIDTH), |ui| {
        widgets::gated_ui(ui, &vm.code, |ui| code_input(ui, &mut memory.code, vm.error.is_some()));
    });
    if let Some(error) = &vm.error {
        error_text(ui, error);
    }
    let entered = ui.input(|input| input.key_pressed(egui::Key::Enter));
    footer_row(
        ui,
        |_| {},
        |ui| {
            let style = (ButtonVariant::Default, ButtonSize::Default);
            submit_button(ui, &vm.connect, memory.code.as_str(), style, entered, out);
            action_button(ui, &vm.cancel, ButtonVariant::Outline, out);
        },
    );
}

/// The six-digit code: two groups of three joined slots (the field's fill and border, the active
/// one with a focus ring) with a dash between, digits only, focused from the start.
fn code_input(ui: &mut Ui, code: &mut String, invalid: bool) {
    let t = theme::tokens(ui.ctx());
    let length = FusionPairingVm::CODE_LENGTH;
    let group = length / 2;
    let group_width = SLOT * group as f32;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(CODE_WIDTH, SLOT), Sense::hover());
    // An unseen field over the slots takes the keys; the slots draw what it holds.
    let edit = ui.put(
        rect,
        TextEdit::singleline(code)
            .char_limit(length)
            .frame(egui::Frame::NONE)
            .text_color(egui::Color32::TRANSPARENT)
            .id(memory_id().with("code")),
    );
    code.retain(|c| c.is_ascii_digit());
    if !edit.has_focus() && ui.is_enabled() && !ui.ctx().memory(|m| m.focused().is_some()) {
        edit.request_focus();
    }
    let painter = ui.painter();
    let digits: Vec<char> = code.chars().collect();
    let border = match invalid {
        true => t.destructive,
        false => t.input,
    };
    let active = edit.has_focus().then(|| digits.len().min(length - 1));
    for half in 0..2 {
        let left = rect.left() + half as f32 * (group_width + 2.0 * SEPARATOR_GAP + SEPARATOR);
        let joined = Rect::from_min_size(egui::pos2(left, rect.top()), Vec2::new(group_width, SLOT));
        painter.rect(
            joined,
            t.radius.md,
            t.field_fill(),
            Stroke::new(stroke::BORDER, border),
            StrokeKind::Inside,
        );
        for inner in 1..group {
            let x = left + SLOT * inner as f32;
            painter.vline(x, joined.y_range(), Stroke::new(stroke::BORDER, border));
        }
        for slot in half * group..(half + 1) * group {
            let at = Rect::from_min_size(
                egui::pos2(left + SLOT * (slot - half * group) as f32, rect.top()),
                Vec2::splat(SLOT),
            );
            if active == Some(slot) {
                painter.rect(
                    at,
                    t.radius.md,
                    egui::Color32::TRANSPARENT,
                    Stroke::new(stroke::FOCUS, t.ring),
                    StrokeKind::Inside,
                );
            }
            if let Some(digit) = digits.get(slot) {
                painter.text(
                    at.center(),
                    egui::Align2::CENTER_CENTER,
                    digit,
                    theme::mono(theme::size::XS),
                    t.popover_foreground,
                );
            }
        }
    }
    let dash = Rect::from_center_size(rect.center(), Vec2::splat(SEPARATOR));
    widgets::paint_lucide(painter, dash, IconId::Minus, t.muted_foreground);
}
