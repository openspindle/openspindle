//! Moving a part in a model's view: the Move tool (M) at the view's top, and with it on, a drag
//! on the selected part moves it (in X and Y, or along the one axis X, Y or Z keeps it to) and
//! the part is mounted where it is dropped, as the panel's Joint Offset fields would put it. The
//! drag's own state lives here, in egui's memory; the app only gets the move when it ends.
//! A press here on the part claims the view's drag, so until it comes up the view neither orbits
//! nor pans. Escape drops a drag, then ends Move.

use egui::{Align, Context, CursorIcon, Id, Key, Layout, Pos2, Rect, Stroke, Ui, UiBuilder, Vec2};
use openspindle_app::MoveAlong;
use openspindle_present::{DesignMoveTarget, DesignMoveVm, IconId, ViewportVm};
use openspindle_scene::{OrbitCamera, Vec2 as SceneVec2, Vec3, pick_surface};

use super::super::prepare::arrange::constrained;
use crate::theme::{self, ControlSize, OVERLAY_INSET, space};
use crate::viewport::{self, pick};
use crate::widgets;
use crate::{Intents, ids};

/// The drag's box, points.
const OUTLINE_WIDTH: f32 = 1.5;
/// The card's padding (`Card size="sm" p-1`).
const PADDING: f32 = space::S1;
/// The step a move takes, mm.
const STEP: f64 = 0.1;

/// A drag of the part.
#[derive(Clone, Debug)]
struct Drag {
    /// Where the part was grabbed, in the scene.
    grab: Vec3,
    start: Pos2,
    /// How far it has moved, mm.
    delta: [f64; 3],
    moved: bool,
}

/// What is under way, kept between frames.
#[derive(Clone, Debug)]
struct Gesture {
    drag: Option<Drag>,
    /// The pointer went down on the part: until it comes up, the view keeps its camera.
    held: bool,
    axes: MoveAlong,
}

impl Default for Gesture {
    fn default() -> Self {
        Self { drag: None, held: false, axes: MoveAlong::Xy }
    }
}

fn state_id(viewport: &ViewportVm) -> Id {
    Id::unique(ids::VIEWPORT).with(viewport.id).with("design.move")
}

/// Before the view reads its pointer: a press on the part while Move is on holds the view's drag.
pub fn claim(ctx: &Context, vm: &DesignMoveVm, viewport: &ViewportVm) {
    let state_id = state_id(viewport);
    let mut gesture: Gesture = ctx.data(|d| d.get_temp(state_id)).unwrap_or_default();
    let view_id = Id::unique(ids::VIEWPORT).with(viewport.id);
    if !gesture.held
        && let (Some(view), Some(target)) = (ctx.read_response(view_id), &vm.target)
        && let Some(at) = press(ctx, &view)
        && grabbed(target, viewport, view.rect, at).is_some()
    {
        gesture.held = true;
        ctx.data_mut(|d| d.insert_temp(state_id, gesture.clone()));
    }
    let focused = ctx.input(|i| i.focused);
    viewport::claim_drag(ctx, viewport.id, gesture.held && focused);
}

pub fn show(ui: &mut Ui, vm: &DesignMoveVm, viewport: &ViewportVm, out: &mut Intents) {
    let ctx = ui.ctx().clone();
    let view_id = Id::unique(ids::VIEWPORT).with(viewport.id);
    let state_id = state_id(viewport);
    let mut gesture: Gesture = ctx.data(|d| d.get_temp(state_id)).unwrap_or_default();

    toolbar(ui, vm, viewport, out);
    let Some(view) = ctx.read_response(view_id) else { return };
    keys(&ctx, vm, &mut gesture, out);
    match &vm.target {
        Some(target) => {
            pointer(&ctx, target, viewport, &view, &mut gesture, out);
            let painter = viewport::marks_painter(&ctx, state_id.with("marks"), view.rect);
            drag_box(&painter, target, viewport.camera, view.rect, &gesture);
            hint(&ctx, state_id, viewport, view.rect, target, &gesture);
        }
        None => gesture = Gesture { axes: gesture.axes, ..Gesture::default() },
    }
    ctx.data_mut(|d| d.insert_temp(state_id, gesture));
}

/// The tool's card at the view's top, centred: the Move button, its tooltip saying what
/// it does, or why it is unavailable.
fn toolbar(ui: &mut Ui, vm: &DesignMoveVm, viewport: &ViewportVm, out: &mut Intents) {
    let view = ui.max_rect();
    let size_id = state_id(viewport).with("size");
    let size = ui.data(|d| d.get_temp::<Vec2>(size_id)).unwrap_or(Vec2::ZERO);
    let at = egui::pos2(view.center().x - size.x / 2.0, view.top() + OVERLAY_INSET);
    let mut bar = ui.new_child(
        UiBuilder::new().max_rect(Rect::from_min_size(at, size)).layout(Layout::left_to_right(Align::Center)),
    );
    let t = theme::tokens(bar.ctx());
    let shown = widgets::card_frame(&t, PADDING)
        .show(&mut bar, |ui| {
            let id = state_id(viewport).with("button");
            widgets::action_icon_sized(ui, id, IconId::Move, &vm.tool, ControlSize::Lg, out);
        })
        .response
        .rect
        .size();
    if shown != size {
        ui.data_mut(|d| d.insert_temp(size_id, shown));
        ui.ctx().request_repaint();
    }
    viewport::keep_clear_of_cube(ui.ctx(), viewport.id, Rect::from_min_size(at, shown));
}

/// M toggles Move; with a part moving, X, Y and Z keep a move to one axis (again for X and Y) and
/// Escape drops a drag, then ends Move. Not while a field, a menu or a dialog has the keyboard.
fn keys(ctx: &Context, vm: &DesignMoveVm, gesture: &mut Gesture, out: &mut Intents) {
    if !viewport::keys_free(ctx) {
        return;
    }
    let pressed = |key: Key| ctx.input(|i| i.key_pressed(key) && !i.modifiers.command && !i.modifiers.alt);
    if pressed(Key::M) && vm.tool.enabled() {
        out.extend(vm.tool.commands().cloned());
    }
    if vm.target.is_none() {
        return;
    }
    if pressed(Key::Escape) {
        gesture.held = false;
        if gesture.drag.take().is_none() {
            out.push(vm.end.clone());
        }
    }
    for (key, axes) in [(Key::X, MoveAlong::X), (Key::Y, MoveAlong::Y), (Key::Z, MoveAlong::Z)] {
        if pressed(key) {
            gesture.axes = if gesture.axes == axes { MoveAlong::Xy } else { axes };
        }
    }
}

/// A press in the view while Move is on, without Shift (a pan) or Cmd.
fn press(ctx: &Context, view: &egui::Response) -> Option<Pos2> {
    let (pressed, at, modifiers) =
        ctx.input(|i| (i.pointer.primary_pressed(), i.pointer.latest_pos(), i.modifiers));
    (pressed && view.hovered() && !modifiers.shift && !modifiers.command).then_some(at).flatten()
}

/// Where the part is grabbed at `p`: the point of the surface under it, when that is the part's
/// or one below it.
fn grabbed(target: &DesignMoveTarget, viewport: &ViewportVm, rect: Rect, p: Pos2) -> Option<Vec3> {
    let at = SceneVec2::new(p.x - rect.left(), p.y - rect.top());
    let hit =
        pick_surface(&viewport.scene, &viewport.camera, at, SceneVec2::new(rect.width(), rect.height()))?;
    target.grab.contains(&hit.pick).then_some(hit.point)
}

fn pointer(
    ctx: &Context,
    target: &DesignMoveTarget,
    viewport: &ViewportVm,
    view: &egui::Response,
    gesture: &mut Gesture,
    out: &mut Intents,
) {
    let (released, down, at, focused) = ctx.input(|i| {
        (i.pointer.primary_released(), i.pointer.primary_down(), i.pointer.latest_pos(), i.focused)
    });
    // A window that lost focus may never see the release: nothing stays held.
    if !focused {
        gesture.held = false;
        gesture.drag = None;
    }
    if let Some(p) = press(ctx, view)
        && let Some(grab) = grabbed(target, viewport, view.rect, p)
    {
        gesture.drag = Some(Drag { grab, start: p, delta: [0.0; 3], moved: false });
    }
    if let (Some(drag), Some(p)) = (gesture.drag.as_mut(), at)
        && down
    {
        drag.moved |= p.distance(drag.start) > pick::CLICK;
        if drag.moved {
            let rect = view.rect;
            let ray = viewport.camera.ray(
                SceneVec2::new(p.x - rect.left(), p.y - rect.top()),
                SceneVec2::new(rect.width(), rect.height()),
            );
            if let Some(to) = constrained(drag.grab, gesture.axes, ray) {
                let raw = [to.x - drag.grab.x, to.y - drag.grab.y, to.z - drag.grab.z].map(f64::from);
                if raw.iter().all(|v| v.is_finite()) {
                    drag.delta = raw.map(|v| (v / STEP).round() * STEP + 0.0);
                }
            }
        }
    }
    if released || !down {
        if let Some(drag) = gesture.drag.take()
            && drag.moved
            && drag.delta.iter().any(|v| v.abs() > 1e-9)
        {
            out.push(target.move_by(drag.delta));
        }
        if !view.is_pointer_button_down_on() {
            gesture.held = false;
        }
    }
    if gesture.drag.is_some() {
        ctx.set_cursor_icon(CursorIcon::Grabbing);
    } else if view.hovered()
        && !down
        && view.hover_pos().and_then(|p| grabbed(target, viewport, view.rect, p)).is_some()
    {
        ctx.set_cursor_icon(CursorIcon::Grab);
    }
}

/// While a drag moves the part, its box where the drag has it: the part moves when the drag ends.
/// At rest the selection shows as the view's tint.
fn drag_box(
    painter: &egui::Painter,
    target: &DesignMoveTarget,
    camera: OrbitCamera,
    rect: Rect,
    gesture: &Gesture,
) {
    let Some(drag) = gesture.drag.as_ref().filter(|drag| drag.moved) else { return };
    let t = theme::tokens(painter.ctx());
    let stroke = Stroke::new(OUTLINE_WIDTH, t.primary);
    let corner = |i: usize| {
        let p = target.corners[i];
        let moved = [p[0] + drag.delta[0], p[1] + drag.delta[1], p[2] + drag.delta[2]];
        viewport::screen(&camera, rect, viewport::scene_point(moved)).0
    };
    for (a, b) in BOX_EDGES {
        painter.line_segment([corner(a), corner(b)], stroke);
    }
}

/// A box's twelve edges, by corner index (bit 0 X, bit 1 Y, bit 2 Z).
const BOX_EDGES: [(usize, usize); 12] =
    [(0, 1), (2, 3), (4, 5), (6, 7), (0, 2), (1, 3), (4, 6), (5, 7), (0, 4), (1, 5), (2, 6), (3, 7)];

/// The hint card under the view: the part, and how far a drag has gone or what dragging does.
fn hint(
    ctx: &Context,
    id: Id,
    viewport: &ViewportVm,
    view: Rect,
    target: &DesignMoveTarget,
    gesture: &Gesture,
) {
    let colour = theme::tokens(ctx).muted_foreground;
    let description = match gesture.drag.as_ref().filter(|drag| drag.moved) {
        Some(drag) => viewport::hint_text(&target.drag_text(drag.delta), true, colour),
        None => viewport::hint_text(&target.hint, false, colour),
    };
    viewport::view_hint(ctx, id, viewport.id, view, &target.name, description);
}
