//! Home: Import NC Files and Connect Autodesk Fusion as buttons at the top, then the documents
//! open in Autodesk Fusion, the recent projects and the models, each a row of model tiles with
//! their pictures (an empty state while there are none). A tile emits its action on a click; its
//! tooltip gives a fact, or why it is off.

use egui::{Align, Frame, Id, Layout, Rect, ScrollArea, Ui, UiBuilder, Vec2};
use openspindle_present::{HomeSectionVm, HomeVm};

use super::PAGE_PADDING;
use crate::theme::{self, space};
use crate::widgets::{self, ButtonVariant};
use crate::{Intents, ids};

/// The column's greatest width: wider windows leave margins.
const MAX_WIDTH: f32 = theme::width::PAGE_MAX;
/// The gap between the sections.
const SECTION_GAP: f32 = space::S8;
/// How wide the model filter is at least.
const FILTER: f32 = 130.0;

pub fn show(ui: &mut Ui, vm: &HomeVm, out: &mut Intents) {
    ScrollArea::vertical().id_salt(Id::unique(ids::HOME)).auto_shrink([false, false]).show(ui, |ui| {
        Frame::new().inner_margin(theme::pad(PAGE_PADDING)).show(ui, |ui| {
            let width = ui.available_width().min(MAX_WIDTH);
            let left = ui.max_rect().left() + (ui.available_width() - width) / 2.0;
            let column = Rect::from_min_size(
                egui::pos2(left, ui.cursor().top()),
                Vec2::new(width, ui.available_height()),
            );
            ui.scope_builder(UiBuilder::new().max_rect(column).layout(Layout::top_down(Align::Min)), |ui| {
                ui.set_width(width);
                ui.spacing_mut().item_spacing.y = SECTION_GAP;
                imports(ui, vm, out);
                section(ui, &vm.fusion, out);
                section(ui, &vm.recent, out);
                section(ui, &vm.models, out);
            });
        });
    });
}

/// Import NC Files and, while Autodesk Fusion is not connected, Connect Autodesk Fusion, side by
/// side.
fn imports(ui: &mut Ui, vm: &HomeVm, out: &mut Intents) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = space::S2;
        widgets::action_button(ui, &vm.import_files, ButtonVariant::Outline, out);
        if let Some(connect) = &vm.connect_fusion {
            widgets::action_button(ui, connect, ButtonVariant::Outline, out);
        }
    });
}

/// A row's header, its filter, then its tiles, or its empty state.
fn section(ui: &mut Ui, vm: &HomeSectionVm, out: &mut Intents) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = space::S3;
        widgets::section_header(ui, &vm.header, out);
        if let Some(filter) = &vm.filter {
            ui.horizontal(|ui| {
                widgets::action_select(
                    ui,
                    Id::unique(ids::HOME).with(&vm.header.title).with("filter"),
                    None,
                    filter,
                    FILTER,
                    out,
                );
            });
        }
        if let Some(failures) = &vm.failures {
            widgets::alert_vm(ui, failures, out);
        }
        widgets::load_vm(ui, &vm.tiles, out, |ui, tiles, out| match tiles.is_empty() {
            true => {
                widgets::empty_vm(ui, &vm.empty, out);
            }
            false => widgets::model_tiles(ui, tiles, out),
        });
    });
}
