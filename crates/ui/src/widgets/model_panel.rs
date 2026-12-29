//! A model's panel, wherever it shows (the model page, the setup's inspector): its title bar, then
//! what the setup cannot place of it, its name, its categories, its material, a box's size, its
//! Joint (or the Constraints an occurrence is placed by) and its flags, each one horizontal row.

use egui::{Align, Id, Layout, Ui, Vec2};
use openspindle_present::{
    AxesFieldVm, ConstraintsVm, IconId, JointFieldsVm, JointPositionVm, ModelPanelVm, PointChoiceVm,
    SelectFieldVm,
};

use super::{AlertVariant, ButtonVariant, Control, FIELD_GAP, GROUP_GAP};
use crate::Intents;
use crate::theme::{self, CONTROL_HEIGHT, ControlSize, space};

/// Space between the controls sharing a row.
const GAP: f32 = space::S1_5;

/// `vm`'s panel; its controls are named under `id`.
pub fn model_panel(ui: &mut Ui, id: Id, vm: &ModelPanelVm, out: &mut Intents) {
    super::inspector_panel(ui, id, &vm.title, FIELD_GAP, |ui| {
        let id = id.with(&vm.key);
        if !vm.problems.is_empty() {
            super::alert_bullets(ui, AlertVariant::Destructive, vm.problems.iter().map(String::as_str));
        }
        let fields = [
            ("name", &vm.name),
            ("categories", &vm.categories),
            ("material", &vm.material),
            ("physical", &vm.physical_material),
        ];
        for (key, field) in fields {
            if let Some(field) = field {
                super::field_vm(ui, id.with(key), field, Control::Fill, out);
            }
        }
        if let Some(size) = &vm.size {
            super::field_vm(ui, id.with("size"), size, Control::Fill, out);
        }
        if let Some(joint) = &vm.joint {
            group(ui, joint.legend, |ui| joint_fields(ui, id.with("joint"), joint, out));
        }
        if let Some(constraints) = &vm.constraints {
            group(ui, constraints.legend, |ui| {
                constraint_fields(ui, id.with("constraints"), constraints, out)
            });
        }
        if !vm.flags.is_empty() {
            ui.add_space(GROUP_GAP - ui.spacing().item_spacing.y);
            for flag in &vm.flags {
                super::check_field(ui, flag, out);
            }
        }
    });
}

/// A group of fields after the ones above it: its legend, then its fields.
fn group(ui: &mut Ui, legend: &str, add: impl FnOnce(&mut Ui)) {
    ui.add_space(GROUP_GAP - ui.spacing().item_spacing.y);
    super::field_set(ui, legend, None, add);
}

/// `vm`'s select after its label, as wide as the row.
fn select_field(ui: &mut Ui, id: Id, vm: &SelectFieldVm, out: &mut Intents) {
    super::field_row(ui, &vm.label, vm.hint.as_deref(), Control::Fill, |ui| {
        let width = ui.available_width();
        super::action_select(ui, id, None, vm, width, out);
    });
}

/// `vm`'s fields, one to a row, its label on the first.
fn axes(ui: &mut Ui, id: Id, vm: &AxesFieldVm, out: &mut Intents) {
    super::axes_field(ui, id, vm, super::AxesLayout::Rows, &[], out);
}

/// Pick in the 3D view, pressed while it waits for a click.
fn pick_button(ui: &mut Ui, vm: &PointChoiceVm, out: &mut Intents) {
    let variant = match vm.pick.pressed() {
        true => ButtonVariant::Secondary,
        false => ButtonVariant::Ghost,
    };
    super::action_icon_button(ui, IconId::Crosshair, &vm.pick, variant, ControlSize::Sm, out);
}

/// A point of another model: its select, with Pick at the row's end.
fn point_choice(ui: &mut Ui, id: Id, vm: &PointChoiceVm, out: &mut Intents) {
    super::field_row(ui, &vm.select.label, vm.select.hint.as_deref(), Control::Fill, |ui| {
        let size = Vec2::new(ui.available_width(), CONTROL_HEIGHT);
        ui.allocate_ui_with_layout(size, Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            pick_button(ui, vm, out);
            let width = ui.available_width();
            super::action_select(ui, id, None, &vm.select, width, out);
        });
    });
}

/// The Joint: its type, the points it joins, its offset and angle, a Slider's or Revolute's axis
/// and limits, then where an occurrence holds it.
fn joint_fields(ui: &mut Ui, id: Id, vm: &JointFieldsVm, out: &mut Intents) {
    if let Some(kind) = &vm.kind {
        super::field_vm(ui, id.with("kind"), kind, Control::Fill, out);
    }
    if let Some(to) = &vm.to {
        point_choice(ui, id.with("to"), to, out);
    }
    if let Some(from) = &vm.from {
        select_field(ui, id.with("from"), from, out);
    }
    for (key, field) in [("offset", &vm.offset), ("angle", &vm.angle), ("axis", &vm.axis)] {
        if let Some(field) = field {
            super::field_vm(ui, id.with(key), field, Control::Fill, out);
        }
    }
    for (at, field) in vm.range.iter().enumerate() {
        super::field_vm(ui, id.with("range").with(at), field, Control::Fill, out);
    }
    if let Some(position) = &vm.position {
        position_row(ui, id.with("position"), position, out);
    }
}

/// Position: Value, Clamp Stock or Contact, the number beside Value, or how far it is, muted, at
/// the row's end; then the point it is in contact with.
fn position_row(ui: &mut Ui, id: Id, vm: &JointPositionVm, out: &mut Intents) {
    super::field_row(ui, &vm.mode.label, vm.mode.hint.as_deref(), Control::Fill, |ui| {
        let t = theme::tokens(ui.ctx());
        ui.spacing_mut().item_spacing.x = GAP;
        if vm.value.is_none() {
            ui.label(super::numeric_text(&vm.resolved, theme::size::XS, t.muted_foreground));
        }
        let rest = Vec2::new(ui.available_width(), CONTROL_HEIGHT);
        ui.allocate_ui_with_layout(rest, Layout::left_to_right(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            let controls = ui.available_width();
            let select = match &vm.value {
                Some(_) => (controls - GAP) / 2.0,
                None => controls,
            };
            super::action_select(ui, id.with("mode"), None, &vm.mode, select, out);
            if let Some(value) = &vm.value {
                let field = Vec2::new(select, CONTROL_HEIGHT);
                ui.allocate_ui_with_layout(field, Layout::left_to_right(Align::Center), |ui| {
                    super::number_field(ui, id.with("value"), value, out)
                });
            }
        });
    });
    if let Some(contact) = &vm.contact {
        point_choice(ui, id.with("contact"), contact, out);
    }
}

/// The Constraints: each with Remove at its type's end, its own point and the other's; adding
/// one; then where it is along what they leave free.
fn constraint_fields(ui: &mut Ui, id: Id, vm: &ConstraintsVm, out: &mut Intents) {
    for (at, constraint) in vm.constraints.iter().enumerate() {
        let id = id.with(at);
        super::field_row(ui, &constraint.kind.label, None, Control::Fill, |ui| {
            let size = Vec2::new(ui.available_width(), CONTROL_HEIGHT);
            ui.allocate_ui_with_layout(size, Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = GAP;
                super::action_icon_button(
                    ui,
                    IconId::Trash2,
                    &constraint.remove,
                    ButtonVariant::Ghost,
                    ControlSize::Sm,
                    out,
                );
                let width = ui.available_width();
                super::action_select(ui, id.with("kind"), None, &constraint.kind, width, out);
            });
        });
        if let Some(datum) = &constraint.datum {
            select_field(ui, id.with("datum"), datum, out);
        }
        select_field(ui, id.with("own"), &constraint.own, out);
        point_choice(ui, id.with("other"), &constraint.other, out);
    }
    point_choice(ui, id.with("add"), &vm.add, out);
    if let Some(free) = &vm.free {
        axes(ui, id.with("free"), free, out);
    }
    if let Some(angle) = &vm.angle {
        axes(ui, id.with("angle"), angle, out);
    }
}
