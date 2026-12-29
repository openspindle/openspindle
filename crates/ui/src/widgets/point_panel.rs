//! A point's panel, wherever it shows (the model page, the setup's inspector): its title bar, then
//! its name, feature and direction, its position in its model with Pick at the first row's end,
//! and where the setup places it as read-only rows.

use egui::{Id, Ui};
use openspindle_present::PointPanelVm;

use super::{Control, FIELD_GAP};
use crate::Intents;

/// `vm`'s panel; its controls are named under `id`.
pub fn point_panel(ui: &mut Ui, id: Id, vm: &PointPanelVm, out: &mut Intents) {
    super::inspector_panel(ui, id, &vm.title, FIELD_GAP, |ui| {
        let id = id.with(&vm.key);
        for (key, field) in [("name", &vm.name), ("feature", &vm.feature), ("direction", &vm.direction)] {
            if let Some(field) = field {
                super::field_vm(ui, id.with(key), field, Control::Fill, out);
            }
        }
        if let Some(position) = &vm.position {
            let mut row = position.clone();
            row.end.extend(vm.pick.clone());
            super::field_vm(ui, id.with("position"), &row, Control::Fill, out);
        }
        for reading in &vm.readings {
            super::xyz_row(ui, reading);
        }
    });
}
