//! A model's document's panel under its tree, which scrolls: the model panel of the model or of a
//! model it is made of, the point panel of a named point, or the readings of a face, an edge or a
//! vertex of its exact geometry; an Origin leaves it empty.

use egui::{Id, Ui};
use openspindle_present::{DesignPanelVm, DesignVm};

use crate::widgets;
use crate::{Intents, ids};

fn id(what: &str) -> Id {
    Id::unique(ids::SIDEBAR).with(what)
}

pub fn show(ui: &mut Ui, vm: &DesignVm, out: &mut Intents) {
    let base = id("design").with(vm.document);
    match &vm.panel {
        DesignPanelVm::Empty => {}
        DesignPanelVm::Model(model) => widgets::model_panel(ui, base, model, out),
        DesignPanelVm::Point(point) => widgets::point_panel(ui, base, point, out),
        DesignPanelVm::Entity(entity) => {
            widgets::inspector_panel(ui, base, &entity.title, widgets::FIELD_GAP, |ui| {
                for reading in &entity.readings {
                    widgets::reading(ui, reading);
                }
            });
        }
    }
}
