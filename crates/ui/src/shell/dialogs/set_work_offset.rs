//! The Set Work Offset dialog: machine X and Y, Cancel and Set Work Offset. The entries stay in UI
//! memory while it is open; each opening starts again.

use egui::{Id, Ui};
use openspindle_ports::Axis;
use openspindle_present::{NumberFieldVm, SetWorkOffsetVm};

use super::{footer_row, header, just_opened};
use crate::widgets::{
    self, ButtonSize, ButtonVariant, Control, action_button, number_entry, set_entry_text, submit_button,
};
use crate::{Intents, ids};

/// Names the dialog's memory, the entries salted with their axis.
const MEMORY: &str = "set_work_offset";

fn memory_id() -> Id {
    Id::unique(ids::DIALOG).with(MEMORY)
}

fn entry_id(axis: Axis) -> Id {
    memory_id().with(openspindle_present::format::axis_letter(axis))
}

pub fn show(ui: &mut Ui, vm: &SetWorkOffsetVm, out: &mut Intents) {
    if just_opened(ui) {
        let (x, y) = vm.entries.as_ref().map_or(("", ""), |entries| (entries.x.as_str(), entries.y.as_str()));
        set_entry_text(ui.ctx(), entry_id(Axis::X), x);
        set_entry_text(ui.ctx(), entry_id(Axis::Y), y);
    }
    header(ui, vm.title, None);
    let [x, y] = [coordinate(ui, &vm.x), coordinate(ui, &vm.y)];
    let entered = [vm.x.take(x), vm.y.take(y)];
    footer_row(
        ui,
        |_| {},
        |ui| {
            let style = (ButtonVariant::Default, ButtonSize::Default);
            submit_button(ui, &vm.set, &entered, style, false, out);
            action_button(ui, &vm.cancel, ButtonVariant::Outline, out);
        },
    );
}

/// A machine coordinate's row, its label explained by its hint; the number in it.
fn coordinate(ui: &mut Ui, vm: &NumberFieldVm) -> Option<f64> {
    widgets::field_row(ui, &vm.label, vm.hint.as_deref(), Control::Fill, |ui| {
        number_entry(ui, memory_id().with(&vm.key), vm).value
    })
    .inner
}
