//! Device: the machine's header (name, Connect, Unlock, Stop), the diagnosis, and the
//! cards in two columns that scroll on their own (one column on a narrow page). Every control is enabled as its view model's availability says. Each
//! card is drawn by its own file; this one lays out the page and the frame the cards share.

mod accessories;
pub(crate) mod anchors;
mod camera;
mod configuration;
pub(crate) mod coordinates;
pub(crate) mod diagnosis;
mod header;
mod height_map;
pub(crate) mod jog;
mod overrides;
mod simulator;
mod spindle;
mod status;
pub(crate) mod tool;

use egui::{Align, Id, Layout, ScrollArea, Ui, Vec2};
use openspindle_present::DeviceVm;

use super::PAGE_PADDING;
use crate::theme::{self, space};

use crate::{Intents, ids};

/// The gap between the cards.
const GAP: f32 = space::S4;
/// The page width from which the cards stand in two columns.
const TWO_COLUMNS_FROM: f32 = 1024.0;
/// The right column's least width (`minmax(320px, 1fr)`); the left one has 1.2 shares to its 1.
const RIGHT_MIN: f32 = theme::width::CARD_MIN;
const LEFT_SHARE: f32 = 1.2;

pub fn show(ui: &mut Ui, vm: &DeviceVm, out: &mut Intents) {
    let page = ui.available_width();
    egui::Frame::new().inner_margin(theme::pad(PAGE_PADDING)).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = GAP;
        // The header, with Stop, stays; the cards scroll under it.
        header::show(ui, &vm.header, out);
        diagnosis::show(ui, &vm.diagnosis, out);
        let left = |ui: &mut Ui, out: &mut Intents| {
            camera::show(ui, &vm.camera, out);
            status::show(ui, &vm.status);
            accessories::show(ui, &vm.accessories, out);
            overrides::show(ui, &vm.overrides, out);
            anchors::show(ui, &vm.anchors, out);
        };
        let right = |ui: &mut Ui, out: &mut Intents| {
            coordinates::show(ui, &vm.coordinates, out);
            jog::show(ui, &vm.jog, out);
            spindle::show(ui, &vm.spindle, out);
            tool::show(ui, &vm.tool, out);
            configuration::show(ui, &vm.configuration, out);
            height_map::show(ui, &vm.height_map, out);
            simulator::show(ui, &vm.simulator, out);
        };
        let height = ui.available_height();
        match page < TWO_COLUMNS_FROM {
            true => {
                scrolled(ui, "page", Vec2::new(ui.available_width(), height), |ui| {
                    left(ui, out);
                    right(ui, out);
                });
            }
            false => {
                // `grid-cols-[minmax(0,1.2fr)_minmax(320px,1fr)]`
                let shared = (ui.available_width() - GAP).max(0.0);
                let right_width = (shared / (1.0 + LEFT_SHARE)).max(RIGHT_MIN).min(shared);
                let left_width = shared - right_width;
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = GAP;
                    scrolled(ui, "left", Vec2::new(left_width, height), |ui| left(ui, out));
                    scrolled(ui, "right", Vec2::new(right_width, height), |ui| right(ui, out));
                });
            }
        }
    });
}

/// A column of cards `size` big that scrolls on its own, the cards `GAP` apart.
fn scrolled(ui: &mut Ui, salt: &str, size: Vec2, add_contents: impl FnOnce(&mut Ui)) {
    ui.allocate_ui_with_layout(size, Layout::top_down_justified(Align::Min), |ui| {
        ui.set_width(size.x);
        ui.set_height(size.y);
        ScrollArea::vertical().id_salt(Id::unique(ids::DEVICE).with(salt)).auto_shrink([false, false]).show(
            ui,
            |ui| {
                ui.spacing_mut().item_spacing.y = GAP;
                add_contents(ui);
            },
        );
    });
}
