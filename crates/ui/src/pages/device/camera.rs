//! The Camera card: its header with Start/Stop and Fullscreen, then the camera's picture
//! (`aspect-video`) while there is one, as `pages::camera_view` draws it, and the video size.

use egui::{Id, Sense, Ui, Vec2};
use openspindle_present::{CameraFeedVm, CameraPhase, DeviceCameraVm};

use crate::pages::camera_view::{
    ASPECT, CARD_VIEW, FullscreenView, fullscreen, header_band, picture, window_fullscreen,
};
use crate::theme::{self, icon};
use crate::widgets::{self, Control, field_row};
use crate::{Intents, ids};

pub fn show(ui: &mut Ui, vm: &DeviceCameraVm, out: &mut Intents) {
    window_fullscreen(ui.ctx(), vm.fullscreen);
    // Keeps its place in the column while it fills the screen.
    card(ui, vm, vm.fullscreen, out);
    if vm.fullscreen {
        let view = FullscreenView {
            title: vm.title,
            feed: &vm.feed,
            stop: &vm.stop,
            exit: &vm.exit_fullscreen,
            view: CARD_VIEW,
        };
        fullscreen(ui.ctx(), &view, out);
    }
}

/// The card (`Card size="sm" pb-0`): its header, then the picture to its edges while the camera
/// has one or is connecting, then the video size; only their place when `away`.
fn card(ui: &mut Ui, vm: &DeviceCameraVm, away: bool, out: &mut Intents) {
    let t = theme::tokens(ui.ctx());
    // The state shows in the header's Start, Stop or Retry, not in a badge.
    let feed = CameraFeedVm { badge: None, ..vm.feed.clone() };
    widgets::card_frame(&t, 0.0).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let width = ui.available_width();
        header_band(ui, vm.title, &feed, None, &feed.fullscreen, out);
        let connecting = feed.phase == CameraPhase::Connecting;
        if feed.showing() || connecting {
            let (rect, _) = ui.allocate_exact_size(Vec2::new(width, width * ASPECT), Sense::hover());
            ui.painter().rect_filled(rect, 0.0, t.camera_background);
            if !away {
                picture(ui, rect, &feed, CARD_VIEW);
                if !feed.showing() {
                    widgets::paint_spinner(
                        ui,
                        egui::Rect::from_center_size(rect.center(), Vec2::splat(icon::TILE)),
                        t.camera_status,
                    );
                }
            }
        }
        if let Some(size) = &vm.video_size {
            egui::Frame::new().inner_margin(theme::pad(crate::theme::space::S3)).show(ui, |ui| {
                field_row(
                    ui,
                    &size.label,
                    size.hint.as_deref(),
                    Control::Fixed(theme::width::SELECT),
                    |ui| {
                        let width = theme::width::SELECT;
                        widgets::action_select_in(
                            ui,
                            Id::unique(ids::VIDEO_SIZE),
                            None,
                            size,
                            width,
                            true,
                            out,
                        );
                    },
                );
            });
        }
    });
}
