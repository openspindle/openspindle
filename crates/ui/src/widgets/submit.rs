//! A button that sends what was typed beside it, from its
//! `SubmitVm`: enabled as the view model says for the input, its reason as the tooltip when it is
//! not, and the command the view model builds for the input pushed when it is pressed.

use egui::{Align, Id, Layout, RectAlign, Ui};
use openspindle_present::{ActionVm, IconId, NumberFieldVm, NumberInput, Submit, SubmitVm, reason_of};

use super::action::{action_button, gated_button};
use super::button::{ButtonLead, ButtonSize, ButtonVariant, button_width, icon_button_lead};
use super::form::number_entry;
use super::numeric::EntryResponse;
use super::tooltip;
use crate::Intents;
use crate::theme::space;

/// What a submit button did this frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Submitted {
    /// It was pressed (clicked, or submitted from its field) while it was available.
    pub pressed: bool,
    /// What it sends for the input was pushed (its view model had something to send).
    pub sent: bool,
}

/// `vm` as a text button (led by its icon) in `style`, for `input`: pressed (clicked, or
/// `submitted` from its field) while it is available, it pushes what the view model sends for the
/// input.
pub fn submit_button<T: Submit>(
    ui: &mut Ui,
    vm: &SubmitVm<T>,
    input: &T::Input,
    style: (ButtonVariant, ButtonSize),
    submitted: bool,
    out: &mut Intents,
) -> Submitted {
    let availability = vm.availability_for(input);
    let label = vm.label_for(input);
    let clicked = gated_button(ui, &label, vm.icon, &availability, style, vm.tooltip.as_deref()).clicked();
    press(vm, input, (clicked || submitted) && availability.allowed, out)
}

/// `vm` as an icon button (`icon`, its label for assistive technology), as [`submit_button`]; its
/// tooltip is the reason, what it does, or its label.
#[allow(clippy::too_many_arguments)]
pub fn submit_icon<T: Submit>(
    ui: &mut Ui,
    icon: IconId,
    vm: &SubmitVm<T>,
    input: &T::Input,
    (variant, size): (ButtonVariant, ButtonSize),
    submitted: bool,
    out: &mut Intents,
) -> Submitted {
    let availability = vm.availability_for(input);
    let lead = match availability.pending {
        true => ButtonLead::Spinner,
        false => ButtonLead::Icon(icon),
    };
    let response = ui
        .add_enabled_ui(availability.allowed, |ui| icon_button_lead(ui, lead, &vm.label, variant, size))
        .inner;
    let tip = reason_of(&availability).or(vm.tooltip.as_deref()).unwrap_or(&vm.label);
    let clicked = tooltip(response, tip, RectAlign::TOP).clicked();
    press(vm, input, (clicked || submitted) && availability.allowed, out)
}

/// Pushes what `vm` sends for `input` when it was `pressed`.
fn press<T: Submit>(vm: &SubmitVm<T>, input: &T::Input, pressed: bool, out: &mut Intents) -> Submitted {
    let commands = match pressed {
        true => vm.commands(input),
        false => Vec::new(),
    };
    let sent = !commands.is_empty();
    out.extend(commands);
    Submitted { pressed, sent }
}

/// What a [`number_submit`] row did this frame.
pub struct NumberSubmitted {
    /// The field, as [`number_entry`] returns it.
    pub entry: EntryResponse,
    /// What is typed, as the view model takes it (its range, its emptiness).
    pub input: NumberInput,
    /// The button, pressed by a click or by Enter in the field.
    pub submitted: Submitted,
}

/// The row every number sent with a button is: its field (named `id`) taking the width the
/// buttons leave, then `submit` led by its icon in `variant`, then `trailing` as outline buttons.
/// Enter in the field presses `submit`, which is available only as its view model allows for what
/// is typed. Put it in the control of a [`field_row`](super::field_row).
pub fn number_submit<T: Submit<Input = NumberInput>>(
    ui: &mut Ui,
    id: Id,
    field: &NumberFieldVm,
    submit: &SubmitVm<T>,
    variant: ButtonVariant,
    trailing: &[&ActionVm],
    out: &mut Intents,
) -> NumberSubmitted {
    let size = ButtonSize::Default;
    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = space::S2;
        let lead = submit.icon.is_some();
        let mut buttons = button_width(ui, &submit.label, lead, size) + space::S2;
        for action in trailing {
            let lead = action.icon().is_some() || action.pending();
            buttons += button_width(ui, action.label(), lead, size) + space::S2;
        }
        let entry = ui
            .scope(|ui| {
                ui.set_width((ui.available_width() - buttons).max(0.0));
                number_entry(ui, id, field)
            })
            .inner;
        let input = field.take(entry.value);
        let submitted = submit_button(ui, submit, &input, (variant, size), entry.submitted, out);
        for action in trailing {
            action_button(ui, action, ButtonVariant::Outline, out);
        }
        NumberSubmitted { entry, input, submitted }
    })
    .inner
}

/// [`number_submit`] in a [`field_row`](super::field_row) of its own: `field`'s label (explained by
/// its hint) at the start, and the field and its buttons in the control column as wide as
/// `control` says, so the row owns the width the buttons take from the field.
#[allow(clippy::too_many_arguments)]
pub fn number_submit_row<T: Submit<Input = NumberInput>>(
    ui: &mut Ui,
    id: Id,
    field: &NumberFieldVm,
    submit: &SubmitVm<T>,
    variant: ButtonVariant,
    trailing: &[&ActionVm],
    control: super::Control,
    out: &mut Intents,
) -> NumberSubmitted {
    super::field_row(ui, &field.label, field.hint.as_deref(), control, |ui| {
        number_submit(ui, id, field, submit, variant, trailing, out)
    })
    .inner
}
