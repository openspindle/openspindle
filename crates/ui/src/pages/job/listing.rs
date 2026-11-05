//! The G-code listing (P26) and the right column it shares with the console: the header with
//! Follow, the rejected-program alert, the program's rows (headers, change marks, the line on
//! show), click and keyboard seek, sideways scrolling, and the split the user drags between the
//! listing and the console.

use egui::{CursorIcon, Id, Rect, Sense, Stroke, Ui, UiBuilder, Vec2};
use openspindle_present::{ListingVm, ProgramVm};

use super::console;
use crate::theme::{self, space, stroke};
use crate::widgets::{self, AlertVariant};
use crate::{Intents, ids};

/// The listing's and the console's least heights (`minSize`).
const LISTING_MIN: f32 = 120.0;
const CONSOLE_MIN: f32 = 96.0;
/// The console's share of the column until the user drags the split.
const CONSOLE_SHARE: f32 = 0.3;
/// The split's grip.
const GRIP: Vec2 = Vec2::new(space::S6, space::S1);
/// The right column: the listing over the console, with the split between them.
pub fn column(ui: &mut Ui, vm: &ProgramVm, out: &mut Intents) {
    let rect = ui.available_rect_before_wrap();
    let split_id = Id::unique(ids::LISTING).with("split");
    let stored = ui.data_mut(|d| d.get_persisted::<f32>(split_id));
    let console_height = stored
        .unwrap_or(rect.height() * CONSOLE_SHARE)
        .clamp(CONSOLE_MIN, (rect.height() - LISTING_MIN).max(CONSOLE_MIN));
    let split_y = rect.bottom() - console_height;
    let top = rect.with_max_y(split_y);
    let bottom = rect.with_min_y(split_y + stroke::BORDER);
    ui.scope_builder(UiBuilder::new().max_rect(top), |ui| {
        ui.set_clip_rect(top);
        listing(ui, &vm.listing, out);
    });
    handle(ui, rect, split_y, split_id);
    ui.scope_builder(UiBuilder::new().max_rect(bottom), |ui| {
        ui.set_clip_rect(bottom);
        console::show(ui, &vm.console, out);
    });
    ui.advance_cursor_after_rect(rect);
}

/// The split's line with its grip (`ResizableHandle withHandle`); dragging it moves the split,
/// kept in egui's persisted memory.
fn handle(ui: &mut Ui, rect: Rect, y: f32, id: Id) {
    let t = theme::tokens(ui.ctx());
    let grab = ui.style().interaction.resize_grab_radius_side;
    let hit = Rect::from_x_y_ranges(rect.x_range(), y - grab..=y + grab);
    let response = ui.interact(hit, id, Sense::drag());
    let line = y + stroke::BORDER / 2.0;
    ui.painter().hline(rect.x_range(), line, Stroke::new(stroke::BORDER, t.border));
    let grip = Rect::from_center_size(egui::pos2(rect.center().x, line), GRIP);
    ui.painter().rect_filled(grip, t.radius.lg, t.border);
    if response.hovered() || response.dragged() {
        ui.ctx().set_cursor_icon(CursorIcon::ResizeVertical);
    }
    if response.dragged()
        && let Some(pointer) = response.interact_pointer_pos()
    {
        let height =
            (rect.bottom() - pointer.y).clamp(CONSOLE_MIN, (rect.height() - LISTING_MIN).max(CONSOLE_MIN));
        ui.data_mut(|d| d.insert_persisted(id, height));
    }
}

/// The header ("G-code", then Follow), the rejected alert and the
/// program.
fn listing(ui: &mut Ui, vm: &ListingVm, out: &mut Intents) {
    egui::Frame::new().inner_margin(theme::pad_xy(space::S3, space::S2)).show(ui, |ui| {
        widgets::section_header(ui, &vm.header, out);
    });
    if let Some(error) = &vm.rejected {
        let margin = theme::pad_edges(space::S3, space::S3, 0.0, space::S2);
        egui::Frame::new().inner_margin(margin).show(ui, |ui| {
            widgets::alert(ui, AlertVariant::Destructive, None, None, Some(error));
        });
    }
    widgets::separator(ui);
    match &vm.code {
        Some(code) => {
            let id = Id::unique(ids::LISTING);
            if let Some(line) = widgets::code_listing(ui, id, code, out) {
                out.push(vm.seek_line(line));
            }
        }
        None => {
            ui.add_space(space::S6);
            match &vm.loading {
                Some(loading) => widgets::loading(ui, loading),
                None => widgets::empty_vm(ui, &vm.empty, out),
            };
        }
    }
}
