//! The resizable side panels: an `egui::Panel` at exactly the width the view model gives (or the
//! width being dragged), with its own edge to drag. The new width is emitted once, when the
//! pointer is released.

use egui::{CursorIcon, Frame, Id, Panel, Rangef, Rect, Sense, Stroke, Ui};
use openspindle_app::PanelId;
use openspindle_present::ShellVm;

use crate::theme::stroke;
use crate::{Intents, ids, theme};

/// The room the central viewer keeps at least, points.
pub const CENTRAL_MIN: f32 = 320.0;

/// Which side a panel is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

/// A panel's width being dragged (held by the shell until the release).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Drag {
    pub panel: PanelId,
    pub width: f32,
}

/// `width` within `panel`'s range and `room` (but never below the range's start).
pub fn fit(panel: PanelId, width: f32, room: f32) -> f32 {
    let range = panel.range();
    let width = match width.is_finite() {
        true => width,
        false => *range.start(),
    };
    width.clamp(*range.start(), room.clamp(*range.start(), *range.end()))
}

/// The width a panel shows: the one dragged, else the view model's.
pub fn wanted(drag: Option<Drag>, panel: PanelId, width: f32) -> f32 {
    match drag {
        Some(d) if d.panel == panel => d.width,
        _ => width,
    }
}

/// Shows the panel `panel` on `side` at `width`; returns its rect.
pub fn show(ui: &mut Ui, panel: PanelId, side: Side, width: f32, add: impl FnOnce(&mut Ui)) -> Rect {
    let t = theme::tokens(ui.ctx());
    let id = Id::unique(ids::PANEL).with(panel);
    let builder = match side {
        Side::Left => Panel::left(id),
        Side::Right => Panel::right(id),
    };
    builder
        .resizable(false)
        .exact_size(width)
        .frame(Frame::new().fill(t.background))
        .show(ui, |ui| {
            ui.set_clip_rect(ui.max_rect());
            add(ui);
        })
        .response
        .rect
}

/// The drag edge of `panel` (shown at `rect` on `side`): drawn after everything beside it, so it
/// is on top. Updates `drag` while the edge moves and emits the width on release.
pub fn edge(ui: &mut Ui, panel: PanelId, side: Side, rect: Rect, drag: &mut Option<Drag>, out: &mut Intents) {
    let t = theme::tokens(ui.ctx());
    let grab = ui.style().interaction.resize_grab_radius_side;
    let x = match side {
        Side::Left => rect.right(),
        Side::Right => rect.left(),
    };
    let hit = Rect::from_x_y_ranges(x - grab..=x + grab, Rangef::new(rect.top(), rect.bottom()));
    let id = Id::unique(ids::PANEL_EDGE).with(panel);
    let response = ui.interact(hit, id, Sense::drag());
    if response.hovered() || response.dragged() {
        ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
        ui.painter().vline(x, Rangef::new(rect.top(), rect.bottom()), Stroke::new(stroke::FOCUS, t.ring));
    }
    if response.dragged()
        && let Some(pointer) = response.interact_pointer_pos()
    {
        let width = match side {
            Side::Left => pointer.x - rect.left(),
            Side::Right => rect.right() - pointer.x,
        };
        let range = panel.range();
        *drag = Some(Drag { panel, width: width.clamp(*range.start(), *range.end()) });
    }
    if response.drag_stopped()
        && let Some(d) = drag.take().filter(|d| d.panel == panel)
    {
        out.push(ShellVm::panel_width_command(panel, d.width));
    }
}
