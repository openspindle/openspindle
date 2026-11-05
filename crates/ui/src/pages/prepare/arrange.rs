//! Arranging in the Prepare view: a click selects the stock or a fixture; with Move on, the selected
//! item follows drags (along the chosen axes, its points snapping to other points), and clicking
//! one of its points and then another moves it so the two meet. The hint card under the view
//! says what clicking and dragging will do; a right-click opens the arrange menu; M, L, X, Y, Z
//! and Escape act on the selection.
//!
//! The gesture's state lives here, in egui's memory; the app only gets the move when it ends.
//! The view's own pointer handling is the viewport's: a press here on the item claims the view's
//! drag before the view reads it, so until it comes up the view neither orbits nor pans

use egui::{Context, CursorIcon, Id, Key, Painter, Pos2, Rect, Response, Stroke, Ui};
use openspindle_app::MoveAlong;
use openspindle_ports::SetupId;
use openspindle_ports::composition::NodeId;
use openspindle_present::{
    ArrangeTargetVm, ArrangeVm, MarkerStyle, ScenePick, SnapPointVm, ViewportVm, alignment, axes_mask,
};
use openspindle_scene::{OrbitCamera, Vec2 as SceneVec2, Vec3, pick_surface};

use crate::viewport::{self, pick};
use crate::widgets::{self, marker_size};
use crate::{Intents, ids, theme};

/// The arrange menu's width (`ContextMenuContent className="w-60"`).
const MENU_WIDTH: f32 = 240.0;
/// The drag's box, points.
const OUTLINE_WIDTH: f32 = 1.5;

fn dot_size(style: MarkerStyle) -> f32 {
    match style {
        MarkerStyle::Own => marker_size::OWN,
        MarkerStyle::Target => marker_size::TARGET,
        MarkerStyle::Anchor => marker_size::ANCHOR,
    }
}

/// A point as the gesture keeps it.
#[derive(Clone, Debug, PartialEq)]
struct Picked {
    key: String,
    label: String,
    position: [f64; 3],
    own: bool,
}

impl Picked {
    fn of(point: &SnapPointVm, style: MarkerStyle) -> Self {
        Self {
            key: point.key.clone(),
            label: point.label.clone(),
            position: point.position,
            own: style == MarkerStyle::Own,
        }
    }

    /// Whether it is `point`, by its key.
    fn is(&self, point: &SnapPointVm) -> bool {
        self.key == point.key
    }
}

/// A drag of the selected item.
#[derive(Clone, Debug)]
struct Drag {
    /// Where the item was grabbed, in the scene.
    grab: Vec3,
    axes: MoveAlong,
    start: Pos2,
    /// How far it has moved, mm.
    delta: [f64; 3],
    /// Its point and the point that point snapped to.
    snapped: Option<(Picked, Picked)>,
    moved: bool,
}

/// A press on a point, which becomes a click or a drag.
#[derive(Clone, Debug)]
struct Press {
    point: Picked,
    /// Where the item is under the pressed point, when that point is another item's.
    grab: Option<Vec3>,
    at: Pos2,
}

/// The open arrange menu.
#[derive(Clone, Debug)]
struct Menu {
    /// A picked point of the moving item and the point right-clicked: an alignment on offer.
    align: Option<(Picked, Picked)>,
}

/// The gesture under way, kept between frames.
#[derive(Clone, Debug, Default)]
struct Gesture {
    /// The target and whether it moved, which the rest is for: it all goes when they change.
    key: Option<(SetupId, NodeId, bool)>,
    /// The item's point picked to align from.
    from: Option<Picked>,
    /// The point under the pointer.
    hover: Option<Picked>,
    drag: Option<Drag>,
    press: Option<Press>,
    /// The pointer went down on the item or a point (see [`claim`]): until it comes up, the view
    /// keeps its camera and the click selects nothing.
    held: bool,
    menu: Option<Menu>,
}

/// Where the setup's points show in the view: its camera, its rect, and how far the setup is
/// drawn along X from its table coordinates.
struct Projection {
    rect: Rect,
    camera: OrbitCamera,
    offset_x: f64,
}

impl Projection {
    /// A bed point in the scene.
    fn scene(&self, p: [f64; 3]) -> Vec3 {
        viewport::scene_point([p[0] + self.offset_x, p[1], p[2]])
    }

    /// A bed point on the screen, and its depth.
    fn screen(&self, p: [f64; 3]) -> (Pos2, f32) {
        viewport::screen(&self.camera, self.rect, self.scene(p))
    }
}

/// Before the view reads its pointer: a press in Move mode on the item or one of the points holds
/// the view's drag, from this frame's press and what the view's pointer was over last frame.
pub fn claim(ctx: &Context, vm: &ArrangeVm, viewport: &ViewportVm) {
    let view_id = Id::unique(ids::VIEWPORT).with(viewport.id);
    let state_id = view_id.with("arrange");
    let mut gesture: Gesture = ctx.data(|d| d.get_temp(state_id)).unwrap_or_default();
    if !gesture.held
        && let (Some(view), Some(target)) = (ctx.read_response(view_id), &vm.target)
        && let Some(p) = press(ctx, &view, target)
    {
        let projection = projection(&view, viewport, target);
        if point_at(target, &projection, p).is_some()
            || on_item(vm, target, viewport, &projection, p).is_some()
        {
            gesture.held = true;
            ctx.data_mut(|d| d.insert_temp(state_id, gesture.clone()));
        }
    }
    let focused = ctx.input(|i| i.focused);
    viewport::claim_drag(ctx, viewport.id, gesture.held && focused);
}

pub fn show(ui: &mut Ui, vm: &ArrangeVm, viewport: &ViewportVm, out: &mut Intents) {
    let ctx = ui.ctx().clone();
    let view_id = Id::unique(ids::VIEWPORT).with(viewport.id);
    let Some(view) = ctx.read_response(view_id) else { return };
    let state_id = view_id.with("arrange");
    let mut gesture: Gesture = ctx.data(|d| d.get_temp(state_id)).unwrap_or_default();
    let key = vm.target.as_ref().map(|t| (t.setup.clone(), t.item.clone(), t.moving));
    if gesture.key != key {
        let held = gesture.held;
        let menu = gesture.menu.take().map(|_| Menu { align: None });
        gesture = Gesture { key, held, menu, ..Gesture::default() };
    }

    keys(&ctx, vm, &mut gesture, out);
    select_click(vm, viewport, &view, &gesture, out);
    match &vm.target {
        Some(target) => {
            let projection = projection(&view, viewport, target);
            pointer(&ctx, vm, target, viewport, &view, &projection, &mut gesture, out);
            let painter = viewport::marks_painter(&ctx, state_id.with("marks"), view.rect);
            drag_box(&painter, target, &projection, &gesture);
            if target.moving {
                markers(&painter, target, &projection, &gesture);
            }
            hint(&ctx, state_id, viewport, view.rect, target, &gesture);
        }
        None => gesture.held &= view.is_pointer_button_down_on(),
    }
    menu(vm, &view, &mut gesture, out);
    ctx.data_mut(|d| d.insert_temp(state_id, gesture));
}

fn projection(view: &Response, viewport: &ViewportVm, target: &ArrangeTargetVm) -> Projection {
    Projection { rect: view.rect, camera: viewport.camera, offset_x: target.offset_x }
}

// ---------------------------------------------------------------------------------------------
// Keys

/// The tools' keys (Move's M, Lock's L), the moves' axes' keys (X, Y and Z keep a move to one
/// axis, again for X and Y), and Escape, which drops a drag or a picked point, then ends Move,
/// then clears the selection. Not while a field, a menu or a dialog has the keyboard.
fn keys(ctx: &Context, vm: &ArrangeVm, gesture: &mut Gesture, out: &mut Intents) {
    // The arrange menu takes Escape for itself, and closes before this frame's keys are read.
    if gesture.menu.is_some() || !viewport::keys_free(ctx) {
        return;
    }
    let pressed = |key: Key| ctx.input(|i| i.key_pressed(key) && !i.modifiers.command && !i.modifiers.alt);
    let pressed_named = |name: &str| Key::from_name(name).is_some_and(pressed);
    let Some(target) = &vm.target else { return };
    if pressed(Key::Escape) {
        gesture.held = false;
        if gesture.drag.take().is_some() || gesture.press.take().is_some() || gesture.from.take().is_some() {
        } else if target.moving {
            out.push(vm.end_move.clone());
        } else if let Some(clear) = &vm.clear {
            out.push(clear.clone());
        }
    }
    for (key, tool) in target.tool_keys() {
        if pressed_named(key) && tool.enabled() {
            out.extend(tool.commands().cloned());
        }
    }
    if !target.moving {
        return;
    }
    for choice in &vm.move_along {
        if choice.shortcut.is_some_and(pressed_named)
            && let Some(command) = vm.along_key(choice.axes)
        {
            out.push(command);
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Pointer

/// What a click on the view selects, after the viewport's own setup selection, when no press
/// here held it: the stock or a fixture, or nothing.
fn select_click(
    vm: &ArrangeVm,
    viewport: &ViewportVm,
    view: &Response,
    gesture: &Gesture,
    out: &mut Intents,
) {
    if !view.clicked() || gesture.held || viewport.selection.purposed() {
        return;
    }
    let item = hovered_item(viewport);
    if item.as_ref().is_some_and(|item| vm.is_target(item)) {
        return;
    }
    if let Some(select) = vm.select(item.as_ref()) {
        out.push(select);
    }
}

/// What the view's pointer is over, as the viewport last picked it.
fn hovered_item(viewport: &ViewportVm) -> Option<ScenePick> {
    let pick = viewport.live.hover?;
    viewport.picks.get(pick).and_then(|entry| entry.target.clone())
}

#[allow(clippy::too_many_arguments)]
fn pointer(
    ctx: &Context,
    vm: &ArrangeVm,
    target: &ArrangeTargetVm,
    viewport: &ViewportVm,
    view: &Response,
    projection: &Projection,
    gesture: &mut Gesture,
    out: &mut Intents,
) {
    let (released, down, at, modifiers, focused) = ctx.input(|i| {
        (
            i.pointer.primary_released(),
            i.pointer.primary_down(),
            i.pointer.latest_pos(),
            i.modifiers,
            i.focused,
        )
    });
    // A window that lost focus may never see the release: nothing stays held.
    if !focused {
        gesture.held = false;
        gesture.drag = None;
        gesture.press = None;
    }
    let on_item = |p: Pos2| on_item(vm, target, viewport, projection, p);

    // A press in the view while Move is on: on a point, or on the item ([`claim`] held it).
    if let Some(p) = press(ctx, view, target) {
        match point_at(target, projection, p) {
            Some(point) => {
                let grab = match point.own {
                    true => None,
                    false => on_item(p),
                };
                gesture.press = Some(Press { point, grab, at: p });
            }
            None => {
                if let Some(grab) = on_item(p) {
                    gesture.drag = Some(new_drag(grab, p, target));
                }
            }
        }
    }

    if let (Some(press), Some(p)) = (gesture.press.clone(), at)
        && down
        && p.distance(press.at) > pick::CLICK
    {
        // Pulling one of the item's own points grabs the item there; pulling another item's
        // point drawn over the item grabs the item where it was pressed.
        let grab = match press.point.own {
            true => Some(projection.scene(press.point.position)),
            false => press.grab,
        };
        gesture.press = None;
        if let Some(grab) = grab {
            gesture.drag = Some(Drag { start: press.at, ..new_drag(grab, press.at, target) });
        }
    }

    if let (Some(drag), Some(p)) = (gesture.drag.as_mut(), at)
        && down
    {
        drag_to(target, projection, drag, ray_at(viewport, projection, p), p, modifiers.alt);
    }

    if released || !down {
        if let Some(drag) = gesture.drag.take()
            && drag.moved
            && drag.delta.iter().any(|v| v.abs() > 1e-9)
        {
            gesture.from = None;
            out.push(target.move_by(drag.delta));
        }
        if let Some(press) = gesture.press.take()
            && released
        {
            click_point(target, gesture, press.point, out);
        }
        if !view.is_pointer_button_down_on() {
            gesture.held = false;
        }
    }

    // What the pointer is over, for the rings, the title and the cursor.
    let hovering = view.hovered() && gesture.drag.is_none() && gesture.press.is_none() && !down;
    gesture.hover = match (hovering && target.moving, view.hover_pos()) {
        (true, Some(p)) => point_at(target, projection, p),
        _ => None,
    };
    if gesture.drag.is_some() {
        ctx.set_cursor_icon(CursorIcon::Grabbing);
    } else if let Some(point) = &gesture.hover {
        ctx.set_cursor_icon(CursorIcon::PointingHand);
        if let Some(found) = target.points().find(|(p, _)| point.is(p)) {
            widgets::tooltip_at_pointer(view, &target.point_title(found.0));
        }
    } else if hovering && view.hover_pos().and_then(on_item).is_some() {
        ctx.set_cursor_icon(CursorIcon::Grab);
    }

    // A right-click opens the menu; on a point with one of the item's own picked, it offers the
    // alignment, else it selects what it is on first.
    if view.secondary_clicked()
        && let Some(p) = view.interact_pointer_pos()
    {
        let align = match (&gesture.from, target.moving.then(|| point_at(target, projection, p)).flatten()) {
            (Some(from), Some(to)) if !to.own => Some((from.clone(), to)),
            _ => None,
        };
        if align.is_none() {
            select_under(vm, viewport, out);
        }
        gesture.menu = Some(Menu { align });
    }
}

/// Where a press in the view starts arranging: with Move on, without Shift (a pan) or Cmd.
fn press(ctx: &Context, view: &Response, target: &ArrangeTargetVm) -> Option<Pos2> {
    let (pressed, at, modifiers) =
        ctx.input(|i| (i.pointer.primary_pressed(), i.pointer.latest_pos(), i.modifiers));
    (pressed && view.hovered() && target.moving && !modifiers.shift && !modifiers.command)
        .then_some(at)
        .flatten()
}

/// The ray under a point of the window.
fn ray_at(viewport: &ViewportVm, projection: &Projection, p: Pos2) -> openspindle_scene::Ray {
    let rect = projection.rect;
    viewport
        .camera
        .ray(SceneVec2::new(p.x - rect.left(), p.y - rect.top()), SceneVec2::new(rect.width(), rect.height()))
}

/// Where the item is grabbed at `p`: the point of the surface under it, when that is the moving
/// item's (a path drawn over it does not hide it).
fn on_item(
    vm: &ArrangeVm,
    target: &ArrangeTargetVm,
    viewport: &ViewportVm,
    projection: &Projection,
    p: Pos2,
) -> Option<Vec3> {
    if !target.moving {
        return None;
    }
    let rect = projection.rect;
    let at = SceneVec2::new(p.x - rect.left(), p.y - rect.top());
    let hit =
        pick_surface(&viewport.scene, &viewport.camera, at, SceneVec2::new(rect.width(), rect.height()))?;
    let item = viewport.picks.get(hit.pick)?.target.as_ref()?;
    vm.is_target(item).then_some(hit.point)
}

fn new_drag(grab: Vec3, at: Pos2, target: &ArrangeTargetVm) -> Drag {
    Drag { grab, axes: target.axes(), start: at, delta: [0.0; 3], snapped: None, moved: false }
}

/// Selects what a right-click is on when it is a stock or fixture not selected yet.
fn select_under(vm: &ArrangeVm, viewport: &ViewportVm, out: &mut Intents) {
    let Some(pick) = viewport.live.hover else { return };
    let Some(entry) = viewport.picks.get(pick) else { return };
    let Some(target) = &entry.target else { return };
    if vm.is_target(target) || !vm.arranges(target) {
        return;
    }
    if let Some(select) = vm.select(Some(target)) {
        out.extend(entry.click.iter().cloned());
        out.push(select);
    }
}

/// The point nearest `at` within reach: of two within a point of each other, the item's own,
/// then the one nearer the eye.
fn point_at(target: &ArrangeTargetVm, projection: &Projection, at: Pos2) -> Option<Picked> {
    let candidates = target.points().map(|(point, style)| {
        let (shown, depth) = projection.screen(point.position);
        (shown, depth, style == MarkerStyle::Own, (point, style))
    });
    viewport::nearest_on_screen(at, pick::POINT, candidates).map(|(point, style)| Picked::of(point, style))
}

/// A click on a point: the item's own picks it (or drops it), another's aligns the picked one
/// to it.
fn click_point(target: &ArrangeTargetVm, gesture: &mut Gesture, point: Picked, out: &mut Intents) {
    if point.own {
        gesture.from = match gesture.from.as_ref().is_some_and(|from| *from == point) {
            true => None,
            false => Some(point),
        };
        return;
    }
    let Some(from) = gesture.from.take() else { return };
    let delta = alignment(from.position, point.position, target.axes());
    if delta.iter().any(|v| v.abs() > 1e-9) {
        out.push(target.move_by(delta));
    }
}

/// Moves the drag to where the pointer's ray meets its plane or axis, snapping one of the item's
/// points to another's when one comes near, unless Alt is held.
fn drag_to(
    target: &ArrangeTargetVm,
    projection: &Projection,
    drag: &mut Drag,
    ray: openspindle_scene::Ray,
    at: Pos2,
    alt: bool,
) {
    drag.moved |= at.distance(drag.start) > pick::CLICK;
    if !drag.moved {
        return;
    }
    let Some(to) = constrained(drag.grab, drag.axes, ray) else { return };
    let raw = [(to.x - drag.grab.x) as f64, (to.y - drag.grab.y) as f64, (to.z - drag.grab.z) as f64];
    if !raw.iter().all(|v| v.is_finite()) {
        return;
    }
    let snapped = match target.snaps() && !alt {
        true => snap_for(target, projection, drag.axes, raw),
        false => None,
    };
    drag.delta = match &snapped {
        Some((own, other)) => {
            let moved = [0, 1, 2].map(|axis| own.position[axis] + raw[axis]);
            let fix = alignment(moved, other.position, drag.axes);
            [0, 1, 2].map(|axis| raw[axis] + fix[axis])
        }
        None => target.stepped(raw),
    };
    drag.snapped = snapped;
}

/// Where the grabbed point goes: on the bed-parallel plane through it, or along one axis.
pub(in crate::pages) fn constrained(
    grab: Vec3,
    axes: MoveAlong,
    ray: openspindle_scene::Ray,
) -> Option<Vec3> {
    let [x, y, z] = axes_mask(axes);
    if x && y && !z {
        if ray.dir.z.abs() < 1e-6 {
            return None;
        }
        let t = (grab.z - ray.origin.z) / ray.dir.z;
        return Some(ray.at(t));
    }
    if x && y && z {
        // Free: on the plane facing the eye through the grabbed point.
        let normal = -ray.dir;
        let t = (grab - ray.origin).dot(normal) / ray.dir.dot(normal);
        return Some(ray.at(t));
    }
    let axis = match (x, y) {
        (true, _) => Vec3::X,
        (_, true) => Vec3::Y,
        _ => Vec3::Z,
    };
    nearest_on_line(ray, grab, axis)
}

/// The point of the line through `point` along `direction` nearest the ray; None when parallel.
fn nearest_on_line(ray: openspindle_scene::Ray, point: Vec3, direction: Vec3) -> Option<Vec3> {
    let along = ray.dir.dot(direction);
    let denominator = 1.0 - along * along;
    if denominator.abs() < 1e-6 {
        return None;
    }
    let offset = ray.origin - point;
    let t = (direction.dot(offset) - along * ray.dir.dot(offset)) / denominator;
    Some(point + direction * t)
}

/// The nearest pair of a moving point and another within the snap radius, if any.
fn snap_for(
    target: &ArrangeTargetVm,
    projection: &Projection,
    axes: MoveAlong,
    delta: [f64; 3],
) -> Option<(Picked, Picked)> {
    let mask = axes_mask(axes);
    let mut best: Option<(Picked, Picked)> = None;
    let mut nearest = pick::SNAP;
    for (own, _) in target.points().filter(|(_, style)| *style == MarkerStyle::Own) {
        let moved = [0, 1, 2].map(|axis| own.position[axis] + delta[axis]);
        let (from, _) = projection.screen(moved);
        for (other, style) in target.points().filter(|(_, style)| *style != MarkerStyle::Own) {
            let aligned = [0, 1, 2].map(|axis| match mask[axis] {
                true => other.position[axis],
                false => moved[axis],
            });
            let (to, _) = projection.screen(aligned);
            let distance = from.distance(to);
            if distance < nearest {
                nearest = distance;
                best = Some((Picked::of(own, MarkerStyle::Own), Picked::of(other, style)));
            }
        }
    }
    best
}

// ---------------------------------------------------------------------------------------------
// Drawing

/// The delta the item is drawn moved by: a drag's.
fn shown_delta(gesture: &Gesture) -> [f64; 3] {
    gesture.drag.as_ref().filter(|drag| drag.moved).map_or([0.0; 3], |drag| drag.delta)
}

/// While a drag moves the item, its box where the drag has it: the solid moves when the drag
/// ends. At rest the selection shows as the view's tint.
fn drag_box(painter: &Painter, target: &ArrangeTargetVm, projection: &Projection, gesture: &Gesture) {
    if !gesture.drag.as_ref().is_some_and(|drag| drag.moved) {
        return;
    }
    let t = theme::tokens(painter.ctx());
    let stroke = Stroke::new(OUTLINE_WIDTH, t.primary);
    let delta = shown_delta(gesture);
    let (min, max) = (target.bounds.min, target.bounds.max);
    let corner = |i: usize| {
        let pick = |axis: usize, bit: usize| match i & bit {
            0 => min[axis] + delta[axis],
            _ => max[axis] + delta[axis],
        };
        projection.screen([pick(0, 1), pick(1, 2), pick(2, 4)]).0
    };
    for (a, b) in BOX_EDGES {
        painter.line_segment([corner(a), corner(b)], stroke);
    }
}

/// A box's twelve edges, by corner index (bit 0 X, bit 1 Y, bit 2 Z).
const BOX_EDGES: [(usize, usize); 12] =
    [(0, 1), (2, 3), (4, 5), (6, 7), (0, 2), (1, 3), (4, 6), (5, 7), (0, 4), (1, 5), (2, 6), (3, 7)];

/// The points moves line up by, over everything: the item's own where the drag has them, the
/// picked, hovered and snapped ones ringed (rings first, so the dots stay on top).
fn markers(painter: &Painter, target: &ArrangeTargetVm, projection: &Projection, gesture: &Gesture) {
    let t = theme::tokens(painter.ctx());
    let delta = shown_delta(gesture);
    let colour = |style: MarkerStyle| match style {
        MarkerStyle::Own => t.primary,
        MarkerStyle::Target => t.marker_target,
        MarkerStyle::Anchor => t.marker_anchor,
    };
    let snapped = gesture.drag.as_ref().and_then(|drag| drag.snapped.as_ref());
    let ringed = |point: &SnapPointVm| {
        gesture.from.as_ref().is_some_and(|p| p.is(point))
            || gesture.hover.as_ref().is_some_and(|p| p.is(point))
            || snapped.is_some_and(|(own, other)| own.is(point) || other.is(point))
    };
    let place = |point: &SnapPointVm, style: MarkerStyle| {
        let p = point.position;
        let shown = match style {
            MarkerStyle::Own => [p[0] + delta[0], p[1] + delta[1], p[2] + delta[2]],
            _ => p,
        };
        projection.screen(shown).0
    };
    for (point, style) in target.points().filter(|(point, _)| ringed(point)) {
        widgets::marker_ring(
            painter,
            place(point, style),
            marker_size::RING / 2.0,
            colour(style),
            t.marker_rim,
        );
    }
    for (point, style) in target.points() {
        widgets::marker_dot(painter, place(point, style), dot_size(style) / 2.0, colour(style), t.marker_rim);
    }
}

/// The readout under the view while a drag lasts: the item and how far it has gone.
fn hint(
    ctx: &Context,
    id: Id,
    viewport: &ViewportVm,
    view: Rect,
    target: &ArrangeTargetVm,
    gesture: &Gesture,
) {
    let t = theme::tokens(ctx);
    let Some(drag) = gesture.drag.as_ref().filter(|drag| drag.moved && target.moving) else { return };
    let snapped = drag.snapped.as_ref().map(|(_, other)| other.label.as_str());
    let description = viewport::hint_text(&target.drag_text(drag.delta, snapped), true, t.muted_foreground);
    viewport::view_hint(ctx, id, viewport.id, view, &target.name, description);
}

// ---------------------------------------------------------------------------------------------
// Menu

/// The arrange menu, at the pointer while the view is right-clicked: move and lock the selected
/// item, an alignment on offer, the axes moves keep to and snapping.
fn menu(vm: &ArrangeVm, view: &Response, gesture: &mut Gesture, out: &mut Intents) {
    let Some(open) = &gesture.menu else { return };
    let align = open
        .align
        .as_ref()
        .map(|(from, to)| ((from.label.as_str(), from.position), (to.label.as_str(), to.position)));
    let entries = vm.menu(align);
    let shown = widgets::context_menu(view, |ui| {
        widgets::menu_width(ui, MENU_WIDTH);
        widgets::menu_entries(ui, &entries, out);
    });
    if shown.is_none() {
        gesture.menu = None;
    }
}
