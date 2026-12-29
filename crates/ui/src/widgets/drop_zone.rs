//! The dashed area files are dropped on, its items centred: its icon, what to drop, and the
//! buttons that choose files another way.

use std::path::PathBuf;

use egui::{Align, Color32, Layout, Rect, Stroke, Ui, Vec2};
use openspindle_present::{ActionVm, IconId};

use super::{ButtonSize, ButtonVariant, action_button_sized, button_width, hint_label, lucide};
use crate::Intents;
use crate::theme::{self, icon, space, stroke};

/// A dash and the gap after it.
const DASH: f32 = 4.0;
const DASH_GAP: f32 = 3.0;

/// The drop zone: `drop` says what to drop, `actions` choose files by other means (as wide as
/// each other, side by side). The outline takes the ring's colour while files hover over it and
/// `accepts_drop`. Returns the files dropped on it.
pub fn drop_zone(
    ui: &mut Ui,
    accepts_drop: bool,
    drop: &str,
    actions: &[&ActionVm],
    out: &mut Intents,
) -> Vec<PathBuf> {
    let t = theme::tokens(ui.ctx());
    let hovering = accepts_drop && ui.input(|i| !i.raw.hovered_files.is_empty());
    let frame = egui::Frame::new().inner_margin(theme::pad_xy(space::S4, space::S6));
    let shown = frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.vertical_centered(|ui| {
            ui.spacing_mut().item_spacing.y = space::S3;
            // `<FileUp />` at Lucide's own size.
            lucide(ui, IconId::FileUp, icon::VIEW_BOX, t.foreground);
            hint_label(ui, drop, theme::regular(theme::size::XS), t.popover_foreground, None);
            let size = ButtonSize::Default;
            let button = actions
                .iter()
                .map(|action| button_width(ui, action.label(), action.icon().is_some(), size))
                .fold(0.0_f32, f32::max);
            let gap = ui.spacing().item_spacing.x;
            let count = actions.len() as f32;
            ui.allocate_ui_with_layout(
                Vec2::new(count * button + (count - 1.0).max(0.0) * gap, 0.0),
                Layout::left_to_right(Align::Center),
                |ui| {
                    for action in actions {
                        action_button_sized(ui, action, ButtonVariant::Outline, size, button, out);
                    }
                },
            );
        });
    });
    let colour = match hovering {
        true => t.ring,
        false => t.border,
    };
    dashed_rect(ui, shown.response.rect, colour);
    match accepts_drop {
        true => ui.input(|i| i.raw.dropped_files.iter().map(|file| file.path().to_path_buf()).collect()),
        false => Vec::new(),
    }
}

/// A dashed outline, its corners left square.
fn dashed_rect(ui: &Ui, rect: Rect, colour: Color32) {
    let stroke = Stroke::new(stroke::BORDER, colour);
    let [a, b, c, d] = [rect.left_top(), rect.right_top(), rect.right_bottom(), rect.left_bottom()];
    for (from, to) in [(a, b), (b, c), (c, d), (d, a)] {
        ui.painter().add(egui::Shape::dashed_line(&[from, to], stroke, DASH, DASH_GAP));
    }
}
