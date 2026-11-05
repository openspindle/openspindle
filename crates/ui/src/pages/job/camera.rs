//! The camera's picture-in-picture over the 3D view: at its top right
//! while a machine with a camera is connected, twice the size zoomed, and only a button that
//! shows it again when minimized. Its buttons are on the picture: Start/Stop in the middle,
//! Fullscreen, Zoom and Minimize at the top right, showing while it is pointed at once there is
//! a picture.

use egui::{Id, Rect, Sense, Ui, Vec2};
use openspindle_app::ViewportId;
use openspindle_present::{ActionVm, CameraPhase, IconId, JobCameraVm};

use crate::pages::camera_view::{
    ASPECT, FEED_ROUND, FeedShape, FullscreenView, PIP_VIEW, feed_button, fullscreen, picture, status_room,
    status_under, window_fullscreen,
};
use crate::theme::{self, OVERLAY_INSET, space, stroke};
use crate::widgets::{self, ButtonSize, ButtonVariant};
use crate::{Intents, ids};

/// The card's width, and zoomed.
const WIDTH: (f32, f32) = (theme::width::CARD_MIN, 2.0 * theme::width::CARD_MIN);
/// What the card leaves free of the view's width.
const SPARE: f32 = 96.0;
/// The buttons at the picture's top right.
const CORNER: f32 = space::S2;
const CORNER_GAP: f32 = space::S1;
const CORNER_BUTTON: f32 = ButtonSize::Sm.height();
/// Minimized: its card.
const MINIMIZED_INSET: f32 = space::S5;
const MINIMIZED_PADDING: f32 = space::S1;

/// Draws the picture-in-picture over the 3D view that fills `ui`.
pub fn show(ui: &mut Ui, vm: &JobCameraVm, out: &mut Intents) {
    window_fullscreen(ui.ctx(), vm.shown && vm.fullscreen);
    if !vm.shown {
        return;
    }
    if vm.fullscreen {
        let view = FullscreenView {
            title: vm.title,
            feed: &vm.feed,
            stop: &vm.stop,
            exit: &vm.exit_fullscreen,
            view: PIP_VIEW,
        };
        fullscreen(ui.ctx(), &view, out);
        return;
    }
    let area = ui.max_rect();
    if vm.minimized {
        minimized(ui, area, &vm.restore, out);
        return;
    }
    let t = theme::tokens(ui.ctx());
    let full = match vm.zoomed {
        true => WIDTH.1,
        false => WIDTH.0,
    };
    let width = full.min(area.width() - SPARE).max(1.0);
    let size = Vec2::new(width, width * ASPECT);
    let rect = Rect::from_min_size(
        egui::pos2(area.right() - OVERLAY_INSET - size.x, area.top() + OVERLAY_INSET),
        size,
    );
    crate::viewport::keep_clear_of_cube(ui.ctx(), ViewportId::Job, rect);
    // The 3D view's gestures stop at the picture.
    let _ = ui.interact(rect, Id::unique(ids::JOB_CAMERA), Sense::click_and_drag());
    // The picture inside its ring.
    ui.painter().add(widgets::surface(&t, t.camera_background, 0.0).shadow(t.shadow_lg).paint(rect));
    let feed = &vm.feed;
    picture(ui, rect.shrink(stroke::BORDER), feed, PIP_VIEW);

    // Over a picture the buttons show only while it is pointed at.
    let showing = feed.showing();
    if showing && !ui.rect_contains_pointer(rect) {
        return;
    }
    // The middle button, with the status under it while there is no picture.
    let below = match showing {
        true => 0.0,
        false => status_room(ui, feed),
    };
    let toggle_at = Rect::from_center_size(
        egui::pos2(rect.center().x, rect.center().y - below / 2.0),
        Vec2::splat(FEED_ROUND),
    );
    let connecting = feed.phase == CameraPhase::Connecting;
    feed_button(ui, toggle_at, IconId::Play, FeedShape::Round, connecting, &feed.toggle, out);
    if !showing {
        status_under(ui, toggle_at, rect, feed);
    }

    // Right to left: Minimize, Zoom, Fullscreen.
    let mut right = rect.right() - CORNER;
    let mut next = |ui: &mut Ui, icon: IconId, action: &ActionVm| {
        let at = Rect::from_min_size(
            egui::pos2(right - CORNER_BUTTON, rect.top() + CORNER),
            Vec2::splat(CORNER_BUTTON),
        );
        right -= CORNER_BUTTON + CORNER_GAP;
        feed_button(ui, at, icon, FeedShape::Square, false, action, out);
    };
    next(ui, IconId::Minus, &vm.minimize);
    next(ui, IconId::ZoomIn, &vm.zoom);
    next(ui, IconId::Maximize2, &feed.fullscreen);
}

/// Minimized: a small card at the top right with the button that
/// shows the picture again.
fn minimized(ui: &mut Ui, area: Rect, restore: &ActionVm, out: &mut Intents) {
    let t = theme::tokens(ui.ctx());
    let side = ButtonSize::Sm.height() + 2.0 * MINIMIZED_PADDING;
    let rect = Rect::from_min_size(
        egui::pos2(area.right() - MINIMIZED_INSET - side, area.top() + MINIMIZED_INSET),
        Vec2::splat(side),
    );
    crate::viewport::keep_clear_of_cube(ui.ctx(), ViewportId::Job, rect);
    ui.painter().add(widgets::overlay_frame(&t, 0.0).paint(rect));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink(MINIMIZED_PADDING)));
    widgets::action_icon_button(
        &mut child,
        IconId::Camera,
        restore,
        ButtonVariant::Ghost,
        ButtonSize::Sm,
        out,
    );
}
