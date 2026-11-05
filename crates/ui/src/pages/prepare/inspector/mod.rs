//! The inspector under the setup tree: the panel
//! of what the tree selects, which scrolls. The setup's own (its fields, then its accessories),
//! the model panel every node of its composition has, the point panel every point and coordinate
//! has, and an operation's; what has none shows nothing.

mod operation;

use egui::{Id, Ui};
use openspindle_present::InspectorVm;

use crate::widgets::{self, Control, FIELD_GAP};
use crate::{Intents, ids};

/// One of the inspector's ids: the sidebar's, salted with `what`.
pub(super) fn id(what: &str) -> Id {
    Id::unique(ids::SIDEBAR).with(what)
}

pub fn show(ui: &mut Ui, vm: &InspectorVm, out: &mut Intents) {
    match vm {
        InspectorVm::Empty(empty) => {
            widgets::empty_vm(ui, empty, out);
        }
        InspectorVm::Nothing => {}
        InspectorVm::Setup(plate) => {
            let id = id("inspector");
            widgets::inspector_panel(ui, id, &plate.title, FIELD_GAP, |ui| {
                widgets::field_groups(ui, id.with(&plate.id), &plate.groups, Control::Fill, out);
            });
        }
        InspectorVm::Operation(operation) => {
            operation::show(ui, operation, out);
        }
        InspectorVm::Model(model) => widgets::model_panel(ui, id("inspector"), model, out),
        InspectorVm::Point(point) => widgets::point_panel(ui, id("inspector"), point, out),
    }
}
