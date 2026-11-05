//! The Overrides card (P07): the feed and spindle overrides, each a field and Apply.

use egui::{Id, Ui};
use openspindle_present::{OverrideVm, OverridesVm};

use crate::theme::space;
use crate::widgets::{ButtonVariant, CardSize, Control, card, card_header, label_column, number_submit_row};
use crate::{Intents, ids};

pub fn show(ui: &mut Ui, vm: &OverridesVm, out: &mut Intents) {
    card(ui, CardSize::Small, |ui| {
        card_header(ui, &vm.header, out);
        // Both rows share one label column, so their fields line up.
        let total = ui.available_width();
        let labels = [vm.feed.field.label.as_str(), vm.spindle.field.label.as_str()];
        let control = total - label_column(ui, &labels, total) - space::S2;
        override_row(ui, &vm.feed, control, out);
        override_row(ui, &vm.spindle, control, out);
    });
}

/// An override: its label, then the percent typed and Apply. The reported percent is the
/// field's placeholder.
fn override_row(ui: &mut Ui, vm: &OverrideVm, control: f32, out: &mut Intents) {
    let id = Id::unique(ids::OVERRIDE).with(&vm.field.key);
    number_submit_row(
        ui,
        id,
        &vm.field,
        &vm.apply,
        ButtonVariant::Outline,
        &[],
        Control::Fixed(control),
        out,
    );
}
