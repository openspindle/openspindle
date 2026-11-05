//! The pointer on a 3D view, as an orbit view takes it: left drag orbits, middle drag
//! dollies, right drag (or Shift + left) pans (what is under the pointer following it), the wheel
//! or a pinch zooms at the pointer (about what is under it), a double-click fits. Nothing here
//! changes the camera: it hands back the camera it would be.
//! A drag a page claimed (arranging) neither orbits nor pans.

use egui::{Event, MouseWheelUnit, PointerButton, Rect, Response, Ui, Vec2};
use openspindle_scene::{OrbitCamera, Vec2 as SceneVec2, Vec3};

/// The zoom step: `0.95 ^ (|delta| × 0.01)` for a wheel delta or a dolly drag in
/// pixels.
const ZOOM_BASE: f32 = 0.95;
const ZOOM_PER_PIXEL: f32 = 0.01;
/// What a browser reports for one wheel line and one page, pixels (Chromium's wheel delta).
const PIXELS_PER_LINE: f32 = 100.0;
const PIXELS_PER_PAGE: f32 = 800.0;

/// What the pointer did to a view this frame.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Gesture {
    /// The camera after the gesture, if it moved.
    pub camera: Option<OrbitCamera>,
    /// A click (a press that moved at most [`super::pick::CLICK`]), from the view's top left.
    pub click: Option<Vec2>,
    /// A double-click: fit the view.
    pub fit: bool,
}

/// Reads the pointer over the view at `rect` (its interaction `response`); `claimed` when a page
/// has the drag; `dof_offset` when nothing drawn over the view has the pointer (the wheel is the
/// view's only then). `pivot` is the point of the scene under a point of the view (from its top
/// left), which a wheel or pinch zooms about and a pan moves with; without one, the target's
/// depth does.
pub fn read(
    ui: &Ui,
    response: &Response,
    rect: Rect,
    camera: OrbitCamera,
    claimed: bool,
    free: bool,
    pivot: &dyn Fn(SceneVec2) -> Option<Vec3>,
) -> Gesture {
    let height = rect.height();
    let mut cam = camera;
    let mut moved = false;

    if response.dragged() {
        let d = response.drag_delta();
        let shift = ui.input(|i| i.modifiers.shift);
        let primary = response.dragged_by(PointerButton::Primary);
        if primary && !shift && !claimed {
            // A turn is about what is in the middle of the view.
            if response.drag_started()
                && let Some(point) = pivot(corner(rect.size() * 0.5))
            {
                cam.recentre(point);
            }
            cam.orbit(d.x, d.y, height);
            moved = true;
        } else if (primary || response.dragged_by(PointerButton::Secondary)) && !claimed {
            // In perspective, at the depth of what the pointer holds, so that it follows the
            // pointer; the pointer was over it before this frame's move.
            let held = response
                .interact_pointer_pos()
                .filter(|_| camera.perspective())
                .and_then(|p| pivot(corner(p - d - rect.min)))
                .map(|point| camera.world_per_point_at(point, height) / camera.world_per_point(height));
            let scale = held.filter(|s| s.is_finite() && *s > 0.0).unwrap_or(1.0);
            cam.pan(d.x * scale, d.y * scale, height);
            moved = true;
        } else if response.dragged_by(PointerButton::Middle) && d.y != 0.0 {
            // Down zooms out, up zooms in, about the centre.
            cam.zoom_by(ZOOM_BASE.powf(d.y * ZOOM_PER_PIXEL), SceneVec2::ZERO, height);
            moved = true;
        }
    }

    if free
        && response.hovered()
        && let Some(pointer) = response.hover_pos()
    {
        let factor = zoom_factor(ui);
        if factor != 1.0 {
            let at = pointer - rect.center();
            match pivot(corner(pointer - rect.min)) {
                Some(point) => cam.zoom_about(factor, point),
                None => cam.zoom_by(factor, SceneVec2::new(at.x, at.y), height),
            }
            moved = true;
        }
    }

    Gesture { camera: moved.then_some(cam), click: click(response, rect), fit: response.double_clicked() }
}

/// An offset from the view's top left as the scene's vector.
fn corner(offset: Vec2) -> SceneVec2 {
    SceneVec2::new(offset.x, offset.y)
}

/// This frame's zoom from the wheel (without Ctrl or Cmd, which egui turns into zoom) and from
/// pinching: above 1 is closer.
fn zoom_factor(ui: &Ui) -> f32 {
    ui.input(|i| {
        let wheel: f32 = i
            .events
            .iter()
            .filter_map(|e| match e {
                Event::MouseWheel { unit, delta, modifiers, .. } if !modifiers.ctrl && !modifiers.command => {
                    let per_unit = match unit {
                        MouseWheelUnit::Point => 1.0,
                        MouseWheelUnit::Line => PIXELS_PER_LINE,
                        MouseWheelUnit::Page => PIXELS_PER_PAGE,
                    };
                    // egui's y is how far the content moves down; a browser's deltaY is the
                    // opposite, and positive zooms out.
                    Some(-delta.y * per_unit)
                }
                _ => None,
            })
            .sum();
        ZOOM_BASE.powf(wheel * ZOOM_PER_PIXEL) * i.zoom_delta()
    })
}

/// A primary click on the view itself (egui's: released within [`super::pick::CLICK`] of the press,
/// which the shell sets as egui's click distance, and not on a widget over the view such as the
/// toolbar).
fn click(response: &Response, rect: Rect) -> Option<Vec2> {
    if !response.clicked_by(egui::PointerButton::Primary) {
        return None;
    }
    response.interact_pointer_pos().map(|end| end - rect.min)
}
