//! The 3D view as an egui widget: the viewer draws the scene in egui's paint callback; the
//! pointer, the view-options bar and the view cube emit view commands (the camera they would
//! show, a fit, a hover, a click on what is under the pointer). The viewer lives in egui-wgpu's
//! callback resources, made from the window's device; without it the view says why instead.

mod cube;
mod gestures;
mod labels;
mod lighting;
pub(crate) mod picture;
mod select;
mod toolbar;
mod visibility;

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use egui::text::LayoutJob;
use egui::{
    Align, Align2, Area, Context, Id, LayerId, Layout, Order, Painter, Pos2, Rect, Sense, TextFormat, Ui,
    UiBuilder, Vec2,
};
use egui_wgpu::{CallbackResources, CallbackTrait, RenderState, ScreenDescriptor, wgpu};
use openspindle_app::ViewportId;
use openspindle_present::{AlertVm, Anchor, Found, SelectKinds, Severity, ViewportVm};
use openspindle_scene::{Insets, LiveOverlay, Look, Moves, OrbitCamera, Scene, Vec2 as SceneVec2, Vec3};
use openspindle_viewer::{GpuTarget, MovesNear, RenderInput, Target, ViewKey, ViewerGpu};

pub use pick::CLICK as CLICK_TOLERANCE;
pub use picture::picture_looks;

use crate::theme::{OVERLAY_INSET, line, space};
use crate::widgets::CardSize;
use crate::{Intents, ids, theme, widgets};

/// How near the pointer must be to pick something, points, and the view
/// cube's slack: every reach picking in a 3D view has.
pub mod pick {
    /// How far a press may move and still count as a click (`CLICK_TOLERANCE`).
    pub const CLICK: f32 = 5.0;
    /// How near a move or a line the pointer picks it.
    pub const LINE: f32 = 6.0;
    /// How near a path's cuts the pointer picks it (`PART_RADIUS`).
    pub const PART: f64 = 6.0;
    /// How near one of an arranged item's points the pointer picks it (`PICK_RADIUS`).
    pub const POINT: f32 = 9.0;
    /// How near an edge the pointer picks it (`EDGE_RADIUS`).
    pub const EDGE: f32 = 10.0;
    /// How near a target a start snaps to it, and a moving point to another (`SNAP_RADIUS`).
    pub const SNAP: f32 = 10.0;
    /// Of two candidates this near each other on screen, the better one wins, not the nearer
    /// (`betterPick`).
    pub const TIE: f32 = 1.0;
    /// How far past a view cube's step triangle a click still steps.
    pub const STEP_SLACK: f32 = 3.0;
}

/// Past this many moves, hovering tests only the moves the viewer drew near the pointer (its id
/// image) instead of every move on each pointer move.
const GPU_PICK_MOVES: usize = 50_000;

/// How many frames a hover waits for the viewer's ids before it tests every move instead (a view
/// that never holds still, as while the camera follows something).
const IDS_PATIENCE: u32 = 30;

/// What the widget remembers of one view.
struct View {
    size: Vec2,
    /// What a click would select, as last found and sent, the points under the pointer are of,
    /// and where the pointer was and whether ⌘ was held for it (found again when either changes).
    found: Option<Found>,
    anchor: Option<Anchor>,
    picked_at: Option<egui::Pos2>,
    held: bool,
    /// What the view's selection took then (a purpose ending finds what is there again).
    selecting: (SelectKinds, bool),
    /// Frames the hover has waited for the viewer's ids.
    waited: u32,
    /// Where the cube was, clear of what the pages drew over the view.
    cube: Rect,
}

/// The 3D views of the window, by id.
pub struct Viewports {
    /// The window's renderer, holding the viewer in its callback resources.
    render_state: Option<RenderState>,
    /// Why the viewer could not start, if it did not.
    failed: Option<String>,
    /// Set (by the root's device-lost callback) once the GPU device is gone, with why.
    lost: Arc<OnceLock<String>>,
    views: HashMap<ViewportId, View>,
}

impl Viewports {
    /// Starts the viewer on the window's device (eframe's `wgpu_render_state`), for the render
    /// pass `target` describes, and leaves it in the renderer's callback resources; without a
    /// device, the views say why.
    pub fn new(gpu: Option<(RenderState, GpuTarget)>, lost: Arc<OnceLock<String>>) -> Self {
        let (render_state, failed) = match gpu {
            Some((state, target)) => {
                let failed = start(&state, target).err();
                (Some(state), failed)
            }
            None => (None, Some("there is no GPU device".to_owned())),
        };
        if let Some(reason) = &failed {
            log::error!("The 3D view could not start: {reason}");
        }
        Self { render_state, failed, lost, views: HashMap::new() }
    }

    /// Fills the rest of `ui` with the view `vm`.
    pub fn show(&mut self, ui: &mut Ui, vm: &ViewportVm, out: &mut Intents) {
        let t = theme::tokens(ui.ctx());
        let id = Id::unique(ids::VIEWPORT).with(vm.id);
        let rect = ui.available_rect_before_wrap();
        ui.advance_cursor_after_rect(rect);
        let response = ui.interact(rect, id, Sense::click_and_drag());
        let viewport = vm.id;

        let view = self.views.entry(vm.id).or_insert_with(|| View {
            size: Vec2::ZERO,
            found: None,
            anchor: None,
            picked_at: None,
            held: false,
            selecting: (SelectKinds::default(), false),
            waited: 0,
            cube: Rect::NOTHING,
        });
        if view.size != rect.size() && rect.width() >= 1.0 && rect.height() >= 1.0 {
            view.size = rect.size();
            out.push(vm.resized([rect.width(), rect.height()]));
        }
        // The app frames the scene once it knows the view's size; this answers its ask. With a
        // flow's panel over the view's right, the scene frames in the room left of it.
        let fitting = vm.pending_fit.is_some();
        if let Some(fit) = vm.fit(Insets::right(rect.right() - room_right(ui.ctx(), viewport, rect))) {
            out.push(fit);
        }

        let mut look = vm.look.look(theme::palette(&t));
        look.rig = lighting::rig(ui.ctx());
        look.light_outlines = lighting::outlines(ui.ctx(), id);
        let ppp = ui.ctx().pixels_per_point();
        // In range: a rect's size in pixels, rounded.
        let px = |points: f32| (points * ppp).round().max(1.0) as u32;
        let target = Target { viewport_px: [px(rect.width()), px(rect.height())], pixels_per_point: ppp };
        // The window's device while the viewer draws.
        let viewer =
            self.render_state.as_ref().filter(|_| self.failed.is_none() && self.lost.get().is_none());
        let large = vm.scene.toolpaths.iter().map(|path| path.len()).sum::<usize>() > GPU_PICK_MOVES;
        // The moves drawn near a point of the view (points from its top left), for a large program.
        let near = |at: Vec2| {
            if !large {
                return MovesNear::Unavailable;
            }
            let input = RenderInput {
                scene: &vm.scene,
                camera: &vm.camera,
                look: &look,
                live: &vm.live,
                target,
                draw_ids: false,
            };
            // A little past the pick's reach, so that what is at its edge is among them.
            let radius = (pick::LINE + space::S0_5) * ppp;
            moves_near(viewer, view_key(vm.id), &input, [at.x * ppp, at.y * ppp], radius)
        };

        // The cube, clear of what the pages drew over the view last frame; the labels keep off it.
        let covered = ui.ctx().data_mut(|d| {
            let mut covered = d.remove_temp::<Vec<Rect>>(covered_id(viewport)).unwrap_or_default();
            covered.extend(d.remove_temp::<Vec<Rect>>(covers_any_id()).unwrap_or_default());
            covered
        });
        // Whether the view has the pointer at a point: no layer over it and no card the page drew
        // on the view's own layer has it.
        let layer = ui.layer_id();
        let free_at = |at: Pos2| {
            ui.ctx().layer_id_at(at) == Some(layer) && !covered.iter().any(|rect| rect.contains(at))
        };
        let claimed = ui.ctx().data_mut(|d| d.remove_temp::<bool>(claim_id(viewport))).unwrap_or(false);
        let size = SceneVec2::new(rect.width(), rect.height());
        let pivot = |at: SceneVec2| select::zoom_pivot(vm, at, size);
        let free = ui.input(|i| i.pointer.hover_pos()).is_none_or(free_at);
        let gesture = gestures::read(ui, &response, rect, vm.camera, claimed, free, &pivot);
        // A gesture in the frame that answers a fit starts from the camera before the fit: the
        // fit wins.
        if let Some(camera) = gesture.camera.filter(|_| !fitting) {
            out.push(vm.camera_command(camera));
        }
        if gesture.fit && vm.toolbar.fit.enabled() {
            out.push(vm.toolbar.fit.command().clone());
        }
        // A click selects what is under it, as the view's selection says (plainly, or for a
        // purpose); it tests every move when the viewer's ids are not back yet.
        let held = ui.input(|i| i.modifiers.command);
        let keep = |view: &View| match held && vm.selection.kinds.points {
            true => view.anchor.clone(),
            false => None,
        };
        let click = gesture.click.filter(|at| free_at(rect.min + *at));
        if let Some(at) = click {
            let moves = near(at);
            let (found, _) = select::find(vm, at, rect.size(), moves_of(&moves), keep(view));
            out.extend(vm.selection.click(vm.id, &vm.picks, found.as_ref()));
        }

        // What the pointer is over: found again when it moves or ⌘ changes, sent when it
        // changes. Over a large program it waits (repainting) for the ids of this frame, and asks
        // for them.
        let pointer = response.hover_pos().filter(|&p| !response.dragged() && free_at(p));
        let mut draw_ids = false;
        let selecting = (vm.selection.kinds, vm.selection.purposed());
        if pointer != view.picked_at || held != view.held || selecting != view.selecting {
            let moves = pointer.map_or(MovesNear::Unavailable, |p| near(p - rect.min));
            if moves == MovesNear::Pending && view.waited < IDS_PATIENCE {
                view.waited += 1;
                draw_ids = true;
                ui.ctx().request_repaint();
            } else {
                view.waited = 0;
                view.picked_at = pointer;
                view.held = held;
                view.selecting = selecting;
                let (found, anchor) = match pointer {
                    Some(p) => select::find(vm, p - rect.min, rect.size(), moves_of(&moves), keep(view)),
                    None => (None, None),
                };
                view.anchor = anchor;
                if found != view.found {
                    out.extend(vm.selection.hover(vm.id, found.as_ref()));
                    view.found = found;
                }
            }
        }
        select::paint(ui, &response, rect, vm, &look.palette, view.found.as_ref(), view.anchor.as_ref(), out);

        match (&self.failed, self.lost.get()) {
            (None, None) => {
                let callback = ViewerCallback {
                    view: view_key(vm.id),
                    scene: vm.scene.clone(),
                    camera: vm.camera,
                    look,
                    live: vm.live,
                    target,
                    draw_ids,
                };
                ui.painter().add(egui_wgpu::Callback::new_paint_callback(rect, callback));
            }
            (Some(reason), _) => no_view(ui, rect, format!("The 3D view could not start: {reason}"), out),
            (None, Some(reason)) => no_view(ui, rect, format!("The 3D view stopped: {reason}"), out),
        }
        let cube_rect = cube::place(rect, &covered);
        if cube_rect != view.cube {
            view.cube = cube_rect;
            ui.ctx().request_repaint();
        }
        ui.ctx().data_mut(|d| d.insert_temp(cube_id(viewport), cube_rect));
        labels::show(ui, rect, cube_rect, vm, &look.palette);

        // The bar, at the left and centred top to bottom over the view, at the size it had last frame.
        let size_id = toolbar_id(viewport);
        let size = ui.data(|d| d.get_temp::<Vec2>(size_id)).unwrap_or(Vec2::ZERO);
        let at = egui::pos2(rect.left() + OVERLAY_INSET, rect.center().y - size.y / 2.0);
        let mut bar = ui.new_child(
            UiBuilder::new().max_rect(Rect::from_min_size(at, size)).layout(Layout::top_down(Align::Min)),
        );
        toolbar::show(&mut bar, id, rect, &vm.toolbar, &vm.visibility, out);
        let shown = bar.min_rect().size();
        if shown != size {
            ui.data_mut(|d| d.insert_temp(size_id, shown));
            ui.ctx().request_repaint();
        }
        cube::show(ui, id, cube_rect, vm, out);
    }

    /// Drops the views not among `open` (those of documents closed), on the GPU too.
    pub fn keep_only(&mut self, open: &[ViewportId]) {
        let closed: Vec<ViewportId> = self.views.keys().filter(|id| !open.contains(id)).copied().collect();
        for id in closed {
            self.views.remove(&id);
            if let Some(state) = &self.render_state
                && let Some(gpu) = state.renderer.write().callback_resources.get_mut::<ViewerGpu>()
            {
                gpu.forget(view_key(id));
            }
        }
    }

    /// Drops the viewer and what it holds on the GPU (at exit).
    pub fn shutdown(&mut self) {
        self.views.clear();
        if let Some(state) = self.render_state.take() {
            state.renderer.write().callback_resources.remove::<ViewerGpu>();
        }
    }
}

/// Lets a page take a view's primary drag for this frame (arranging): while claimed, a drag
/// neither orbits nor pans; the wheel, hover and clicks stay the view's. Set before the view
/// shows, each frame it holds.
pub fn claim_drag(ctx: &egui::Context, viewport: ViewportId, claimed: bool) {
    ctx.data_mut(|d| d.insert_temp(claim_id(viewport), claimed));
}

fn claim_id(viewport: ViewportId) -> Id {
    Id::unique(ids::VIEWPORT).with(viewport).with("claim")
}

/// Keeps a view's cube clear of `covered` (screen points), something a page or the shell draws
/// over the view: the cube moves below it, or left of it when there is no room below. Set each
/// frame it shows; the cube moves the frame after.
pub fn keep_clear_of_cube(ctx: &Context, viewport: ViewportId, covered: Rect) {
    ctx.data_mut(|d| d.get_temp_mut_or_default::<Vec<Rect>>(covered_id(viewport)).push(covered));
}

fn covered_id(viewport: ViewportId) -> Id {
    Id::unique(ids::VIEWPORT).with(viewport).with("cube.covered")
}

/// Keeps the cube of whichever view shows clear of `covered`, as [`keep_clear_of_cube`]: for
/// what the shell draws over every page (the help and approvals cards).
pub fn keep_cubes_clear(ctx: &Context, covered: Rect) {
    ctx.data_mut(|d| d.get_temp_mut_or_default::<Vec<Rect>>(covers_any_id()).push(covered));
}

fn covers_any_id() -> Id {
    Id::unique(ids::VIEWPORT).with("cube.covered")
}

/// Where a view's cube is when nothing is reserved at its top right.
pub fn cube_home(view: Rect) -> Rect {
    cube::place(view, &[])
}

/// Where the cube of the view `viewport` at `view` is this frame, clear of what was kept clear
/// of it ([`keep_clear_of_cube`]); its home before the view first shows.
pub fn cube_rect(ctx: &Context, viewport: ViewportId, view: Rect) -> Rect {
    ctx.data(|d| d.get_temp::<Rect>(cube_id(viewport))).unwrap_or_else(|| cube_home(view))
}

fn cube_id(viewport: ViewportId) -> Id {
    Id::unique(ids::VIEWPORT).with(viewport).with("cube.rect")
}

fn toolbar_id(viewport: ViewportId) -> Id {
    Id::unique(ids::VIEWER_TOOLBAR).with(viewport).with("size")
}

/// Where the view-options bar of the view `viewport` at `view` is (at the left, centred top to
/// bottom), as it measured itself last frame.
pub fn toolbar_rect(ctx: &Context, viewport: ViewportId, view: Rect) -> Rect {
    let size = ctx.data(|d| d.get_temp::<Vec2>(toolbar_id(viewport))).unwrap_or(Vec2::ZERO);
    Rect::from_min_size(egui::pos2(view.left() + OVERLAY_INSET, view.center().y - size.y / 2.0), size)
}

/// Keeps what is centred at a view's bottom (the picking hint) clear of `covered` (screen
/// points), something a page draws over the view's right side (an interactive flow's panel): the
/// hint centres in the room left of it. Set each frame it shows; the hint moves the frame after.
pub fn reserve_right(ctx: &egui::Context, viewport: ViewportId, covered: Rect) {
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| {
        let (at, rects) = d.get_temp_mut_or_default::<(u64, Vec<Rect>)>(right_id(viewport));
        if *at != pass {
            *at = pass;
            rects.clear();
        }
        rects.push(covered);
    });
}

/// What was reserved at a view's right this frame or the one before (`reserve_right`).
pub fn right_covered(ctx: &Context, viewport: ViewportId) -> Vec<Rect> {
    let pass = ctx.cumulative_pass_nr();
    ctx.data(|d| d.get_temp::<(u64, Vec<Rect>)>(right_id(viewport)))
        .filter(|(at, _)| at + 1 >= pass)
        .map(|(_, rects)| rects)
        .unwrap_or_default()
}

fn right_id(viewport: ViewportId) -> Id {
    Id::unique(ids::VIEWPORT).with(viewport).with("right")
}

/// Where the room of `view` ends at its right: left of what is reserved there (`reserve_right`).
fn room_right(ctx: &Context, viewport: ViewportId, view: Rect) -> f32 {
    right_covered(ctx, viewport)
        .iter()
        .filter(|covered| covered.left() > view.left() && covered.intersects(view))
        .fold(view.right(), |right, covered| right.min(covered.left()))
}

// ---------------------------------------------------------------------------------------------
// What picking and arranging share

/// A point of the scene, as the viewer's vectors are.
pub fn scene_point(p: [f64; 3]) -> Vec3 {
    Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32)
}

/// Where `point` of the scene shows in a view at `rect` seen from `camera` (its projection), and
/// its depth (nearer the eye is less).
pub fn screen(camera: &OrbitCamera, rect: Rect, point: Vec3) -> (Pos2, f32) {
    let size = SceneVec2::new(rect.width(), rect.height());
    let at = camera.project(point, size);
    let depth = camera.view_projection(size).project_point3(point).z;
    (rect.min + Vec2::new(at.x, at.y), depth)
}

/// Whether `point` is in front of the eye (always, orthographic).
pub fn in_view(camera: &OrbitCamera, point: Vec3) -> bool {
    !camera.perspective() || camera.depth(point) > 0.0
}

/// The candidate nearest `at` on screen within `reach`: of two within [`pick::TIE`] of each
/// other, a `preferred` one, then the one nearer the eye. Each candidate is where it shows, its depth, whether it is preferred, and what
/// it is.
pub fn nearest_on_screen<T>(
    at: Pos2,
    reach: f32,
    candidates: impl IntoIterator<Item = (Pos2, f32, bool, T)>,
) -> Option<T> {
    let mut best: Option<(f32, bool, f32, T)> = None;
    for (shown, depth, preferred, candidate) in candidates {
        let distance = shown.distance(at);
        if distance > reach {
            continue;
        }
        let better = match &best {
            None => true,
            Some((nearest, ..)) if (distance - nearest).abs() > pick::TIE => distance < *nearest,
            Some((_, best_preferred, ..)) if preferred != *best_preferred => preferred,
            Some((.., nearer, _)) => depth < *nearer,
        };
        if better {
            best = Some((distance, preferred, depth, candidate));
        }
    }
    best.map(|(.., candidate)| candidate)
}

/// Whether a 3D view may take keys (Escape, a tool's letter): not while a field, a menu or a
/// dialog has the keyboard.
pub fn keys_free(ctx: &Context) -> bool {
    !(ctx.egui_wants_keyboard_input()
        || ctx.any_popup_open()
        || ctx.memory(|m| m.top_modal_layer().is_some()))
}

/// The painter for marks over a view at `rect` (its picked and snapped points), on a layer of
/// their own named `id`: over the view's picture, which is painted after the pages draw, and
/// under its cards and menus.
pub fn marks_painter(ctx: &Context, id: Id, rect: Rect) -> Painter {
    ctx.layer_painter(LayerId::new(Order::Middle, id)).with_clip_rect(rect)
}

/// The hint card at the bottom of a view (a small card at the bottom,
/// at most the view less 140 points wide), named `id`: `title` over `description` (muted). Centred in the room left of what is reserved at the view's right (a flow's panel);
/// the cube keeps clear of it.
pub fn view_hint(
    ctx: &Context,
    id: Id,
    viewport: ViewportId,
    view: Rect,
    title: &str,
    description: LayoutJob,
) {
    let right = room_right(ctx, viewport, view);
    let room = Rect::from_x_y_ranges(view.left()..=right, view.y_range());
    let width = HINT_WIDTH.min(room.width() - HINT_MARGIN);
    if width <= 0.0 {
        return;
    }
    let area = Area::new(id.with("hint"))
        .order(Order::Middle)
        .pivot(Align2::CENTER_BOTTOM)
        .fixed_pos(egui::pos2(room.center().x, view.bottom() - OVERLAY_INSET))
        .interactable(false)
        .constrain(false);
    widgets::overlay_card(ctx, area, CardSize::Small, Some(width), |ui| {
        ui.spacing_mut().item_spacing.y = space::S1;
        widgets::card_title(ui, title);
        let mut job = description;
        job.wrap.max_width = ui.available_width();
        ui.label(job);
    });
}

/// A hint card's description: `text` muted on relaxed lines, its numerals in the mono face when
/// `numeric`.
pub fn hint_text(text: &str, numeric: bool, colour: egui::Color32) -> LayoutJob {
    let mut job = match numeric {
        true => widgets::numeric_text(text, theme::size::XS, colour),
        false => {
            let mut job = LayoutJob::default();
            job.append(text, 0.0, TextFormat::simple(theme::regular(theme::size::XS), colour));
            job
        }
    };
    for section in &mut job.sections {
        section.format.line_height = Some(line::XS_RELAXED);
    }
    job
}

/// The hint card's width, and what it keeps clear of the view's sides together.
const HINT_WIDTH: f32 = theme::width::HINT;
const HINT_MARGIN: f32 = 140.0;

/// The moves the viewer on `state` drew near `at` (pixels from the view's top left) in `view`,
/// as `input` shows it; `Unavailable` without a working viewer.
fn moves_near(
    state: Option<&RenderState>,
    view: ViewKey,
    input: &RenderInput<'_>,
    at: [f32; 2],
    radius: f32,
) -> MovesNear {
    let Some(state) = state else { return MovesNear::Unavailable };
    let renderer = state.renderer.read();
    match renderer.callback_resources.get::<ViewerGpu>() {
        Some(gpu) => gpu.moves_near(&state.device, view, input, at, radius),
        None => MovesNear::Unavailable,
    }
}

/// The moves a pick tests: those the viewer drew near the pointer when it found some, else all.
fn moves_of(near: &MovesNear) -> Moves<'_> {
    match near {
        MovesNear::Found(moves) => Moves::Only(moves),
        MovesNear::Pending | MovesNear::Unavailable => Moves::All,
    }
}

/// Builds the viewer for the window's render pass and puts it in the callback resources.
fn start(state: &RenderState, target: GpuTarget) -> Result<(), String> {
    let gpu = ViewerGpu::new(&state.device, target).map_err(|e| e.to_string())?;
    state.renderer.write().callback_resources.insert(gpu);
    Ok(())
}

/// The viewer's key for a viewport.
fn view_key(id: ViewportId) -> ViewKey {
    match id {
        ViewportId::Job => ViewKey(0),
        ViewportId::Document(document) => ViewKey(1 + u64::from(document.0)),
    }
}

/// One view's frame for the viewer: what it draws, held until egui-wgpu paints.
struct ViewerCallback {
    view: ViewKey,
    scene: Arc<Scene>,
    camera: OrbitCamera,
    look: Look,
    live: LiveOverlay,
    target: Target,
    draw_ids: bool,
}

impl CallbackTrait for ViewerCallback {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        _screen: &ScreenDescriptor,
        _encoder: &mut wgpu::CommandEncoder,
        resources: &mut CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        if let Some(gpu) = resources.get_mut::<ViewerGpu>() {
            let input = RenderInput {
                scene: &self.scene,
                camera: &self.camera,
                look: &self.look,
                live: &self.live,
                target: self.target,
                draw_ids: self.draw_ids,
            };
            gpu.prepare(device, queue, self.view, &input);
        }
        Vec::new()
    }

    fn paint(
        &self,
        _info: egui::PaintCallbackInfo,
        pass: &mut wgpu::RenderPass<'static>,
        resources: &CallbackResources,
    ) {
        if let Some(gpu) = resources.get::<ViewerGpu>() {
            gpu.paint(self.view, pass);
        }
    }
}

/// What a view shows when the viewer cannot draw: `message` says why, in an alert a third of the
/// way down.
fn no_view(ui: &mut Ui, rect: Rect, message: String, out: &mut Intents) {
    let t = theme::tokens(ui.ctx());
    ui.painter().rect_filled(rect, 0.0, theme::viewer_background(&t));
    let width = theme::width::CARD_MIN.min(rect.width());
    let top = egui::pos2(rect.center().x - width / 2.0, rect.top() + rect.height() / 3.0);
    let place = Rect::from_min_size(top, Vec2::new(width, rect.height() / 3.0));
    let alert = AlertVm::of(Severity::Error, None, Some(message));
    ui.scope_builder(UiBuilder::new().max_rect(place), |ui| {
        widgets::alert_vm(ui, &alert, out);
    });
}
