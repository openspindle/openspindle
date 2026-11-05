//! The Accessories card: Beep, the work light with its timer, and the vacuum with its power.

use egui::{Id, Ui};
use openspindle_present::{AccessoriesVm, VacuumPowerVm};

use crate::theme::width;
use crate::widgets::{
    ButtonVariant, CardSize, Control, card, card_header, field_groups, field_row, number_submit,
    set_entry_text,
};
use crate::{Intents, ids};

pub fn show(ui: &mut Ui, vm: &AccessoriesVm, out: &mut Intents) {
    card(ui, CardSize::Small, |ui| {
        card_header(ui, &vm.header, out);
        // The timer's field is narrow; the switches take the row.
        let id = Id::unique(ids::WORK_LIGHT_FIELD);
        field_groups(ui, id, &vm.groups, Control::Fixed(width::FIELD), out);
        vacuum_power(ui, &vm.vacuum_power, out);
    });
}

/// The vacuum's default power: what is typed stays a draft (UI memory, per connection) until
/// Save or Enter sends it. A draft still showing the saved value follows that value.
fn vacuum_power(ui: &mut Ui, vm: &VacuumPowerVm, out: &mut Intents) {
    let field_id = Id::unique(ids::VACUUM_POWER).with(vm.connection());
    // The saved value the field was last given.
    let seed_id = field_id.with("seed");
    let seed = ui.data(|d| d.get_temp::<f64>(seed_id));
    let reload: Vec<_> = vm.reload.iter().collect();
    let field = &vm.field;
    let row = field_row(ui, &field.label, field.hint.as_deref(), Control::Fill, |ui| {
        number_submit(ui, field_id, field, &vm.save, ButtonVariant::Outline, &reload, out)
    });
    let row = row.inner;
    // A field still showing the value it was given follows the saved value.
    if let Some(saved) = vm.saved.filter(|saved| {
        !row.entry.response.has_focus() && Some(*saved) != seed && (seed.is_none() || row.entry.value == seed)
    }) {
        set_entry_text(ui.ctx(), field_id, &field.placeholder);
        ui.data_mut(|d| d.insert_temp(seed_id, saved));
    }
    if let (true, Ok(Some(percent))) = (row.submitted.sent, &row.input) {
        // What was sent is the value the field follows from now on.
        ui.data_mut(|d| d.insert_temp(seed_id, *percent));
    }
}
