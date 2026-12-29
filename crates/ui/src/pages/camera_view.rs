//! The machine camera's view as the Device Camera card and the Job picture-in-picture both draw
//! it: its header, its picture, what shows while there is none, its buttons
//! on the picture, and the camera filling the screen.
//!
//! A stream's picture is uploaded as a texture when a new one comes. The simulator's picture is
//! the scene rendered offscreen through the machine definition's camera, in egui-wgpu's paint callback: the
//! viewer renders it in `prepare` and stretches it over the picture's rect in `paint`.

use std::sync::Arc;

use egui::{
    Color32, ColorImage, Id, Key, Order, Rect, RectAlign, Response, Sense, TextureHandle, TextureOptions, Ui,
    Vec2, ViewportCommand,
};
use egui_wgpu::{CallbackResources, CallbackTrait, ScreenDescriptor, wgpu};
use openspindle_mesh::Rgba;
use openspindle_ports::CameraFrame;
use openspindle_present::{ActionVm, CameraFeedVm, CameraPhase, CameraPictureVm, IconId, SimulatedCameraVm};
use openspindle_scene::{LightRig, LiveOverlay, Look, Scene, Vec3};
use openspindle_viewer::{Lens, OffscreenCamera, OffscreenInput, ViewKey, ViewerGpu};

use crate::theme::{self, icon, space};
use crate::widgets::{self, ButtonSize, ButtonVariant, CardSize};
use crate::{Intents, ids};

/// The views the simulated camera renders under, apart from the window's.
pub(crate) const CARD_VIEW: ViewKey = ViewKey(0xca_0000);
pub(crate) const PIP_VIEW: ViewKey = ViewKey(0xca_0001);

/// The picture's height for its width (`aspect-video`), in the card and the picture-in-picture.
pub(crate) const ASPECT: f32 = 9.0 / 16.0;

/// What shows while there is no picture: a camera, a spinner while connecting, and `STATUS_GAP`
/// above the status.
const STATUS_ICON: f32 = icon::XXL;
const STATUS_GAP: f32 = space::S3;

/// The camera filling the screen, from the Device card or the Job picture-in-picture.
pub(crate) struct FullscreenView<'a> {
    pub title: &'a str,
    pub feed: &'a CameraFeedVm,
    /// The machine's Stop: the shell header's is covered.
    pub stop: &'a ActionVm,
    /// Leaves fullscreen; Escape does too.
    pub exit: &'a ActionVm,
    pub view: ViewKey,
}

/// Puts the window in fullscreen while `on`, and back once it is not, when the camera put it
/// there. Called every frame by the page that shows the camera.
pub(crate) fn window_fullscreen(ctx: &egui::Context, on: bool) {
    let made = Id::unique(ids::CAMERA_FULLSCREEN_MADE);
    let held = ctx.data(|d| d.get_temp::<bool>(made)).unwrap_or(false);
    if on && !held {
        ctx.data_mut(|d| d.insert_temp(made, true));
        ctx.send_viewport_cmd(ViewportCommand::Fullscreen(true));
    } else if !on && held {
        ctx.data_mut(|d| d.remove_temp::<bool>(made));
        ctx.send_viewport_cmd(ViewportCommand::Fullscreen(false));
    }
}

/// The card over the whole window (the window over the whole screen): its header, with the
/// machine's Stop first, then the picture, until Escape or the button leaves it.
pub(crate) fn fullscreen(ctx: &egui::Context, vm: &FullscreenView<'_>, out: &mut Intents) {
    if ctx.input(|i| i.key_pressed(Key::Escape)) {
        out.extend(vm.exit.commands().cloned());
    }
    let rect = ctx.content_rect();
    egui::Area::new(Id::unique(ids::CAMERA_FULLSCREEN)).order(Order::Foreground).fixed_pos(rect.min).show(
        ctx,
        |ui| {
            let t = theme::tokens(ui.ctx());
            ui.set_min_size(rect.size());
            ui.set_max_size(rect.size());
            egui::Frame::new().fill(t.card).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                header_band(ui, vm.title, vm.feed, Some(vm.stop), vm.exit, out);
                let size = Vec2::new(rect.width(), ui.available_height().max(1.0));
                let (picture_rect, _) = ui.allocate_exact_size(size, Sense::hover());
                ui.painter().rect_filled(picture_rect, 0.0, t.camera_background);
                picture(ui, picture_rect, vm.feed, vm.view);
                if !vm.feed.showing() {
                    status(ui, picture_rect, vm.feed);
                }
            });
        },
    );
}

/// The card's header in its band (the gap to the
/// picture under it): the title and badge, then `stop` (fullscreen only), Start/Stop and
/// `fullscreen` (Fullscreen, or leaving it) at the end.
pub(crate) fn header_band(
    ui: &mut Ui,
    title: &str,
    feed: &CameraFeedVm,
    stop: Option<&ActionVm>,
    fullscreen: &ActionVm,
    out: &mut Intents,
) {
    egui::Frame::new().inner_margin(theme::pad(CardSize::Small.padding())).show(ui, |ui| {
        widgets::card_header_with(ui, Some(IconId::Camera), title, None, |ui| {
            ui.spacing_mut().item_spacing.x = space::S1;
            widgets::action_icon_button(
                ui,
                IconId::Maximize2,
                fullscreen,
                ButtonVariant::Ghost,
                ButtonSize::Sm,
                out,
            );
            widgets::action_button_sized(ui, &feed.toggle, ButtonVariant::Ghost, ButtonSize::Sm, 0.0, out);
            if let Some(stop) = stop {
                widgets::action_button(ui, stop, ButtonVariant::Destructive, out);
            }
            // The badge stands after the title: what is left of the row, from its start.
            if let Some(badge) = &feed.badge {
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    widgets::badge_vm(ui, badge);
                });
            }
        });
    });
}

/// What shows while there is no picture: the status under a camera (a spinner while
/// connecting), centred in `rect`.
pub(crate) fn status(ui: &Ui, rect: Rect, feed: &CameraFeedVm) {
    let t = theme::tokens(ui.ctx());
    let height = STATUS_ICON + status_room(ui, feed);
    let icon_rect = Rect::from_center_size(
        egui::pos2(rect.center().x, rect.center().y - height / 2.0 + STATUS_ICON / 2.0),
        Vec2::splat(STATUS_ICON),
    );
    match feed.phase {
        CameraPhase::Connecting => widgets::paint_spinner(
            ui,
            Rect::from_center_size(icon_rect.center(), Vec2::splat(theme::icon::TILE)),
            t.camera_status,
        ),
        _ => widgets::paint_lucide(ui.painter(), icon_rect, IconId::Camera, t.camera_status),
    }
    status_under(ui, icon_rect, rect, feed);
}

/// The status line's height under the picture's middle button (`STATUS_GAP`, then the text), for
/// centring the two together.
pub(crate) fn status_room(ui: &Ui, feed: &CameraFeedVm) -> f32 {
    let galley = ui.painter().layout_no_wrap(
        feed.status.to_owned(),
        theme::regular(theme::size::SM),
        Color32::PLACEHOLDER,
    );
    STATUS_GAP + galley.size().y
}

/// The status line under `above` (the picture's middle button), `STATUS_GAP` below it, centred on
/// `column`.
pub(crate) fn status_under(ui: &Ui, above: Rect, column: Rect, feed: &CameraFeedVm) {
    let t = theme::tokens(ui.ctx());
    let galley = ui.painter().layout_no_wrap(
        feed.status.to_owned(),
        theme::regular(theme::size::SM),
        t.muted_foreground,
    );
    let at = egui::pos2(column.center().x - galley.size().x / 2.0, above.bottom() + STATUS_GAP);
    ui.painter().galley(at, galley, t.muted_foreground);
}

/// Draws the feed's picture in `rect`: the stream's latest, fitted inside it, or the simulator's
/// camera, as tall as `rect` and centred, with `rect`'s background at its sides.
pub(crate) fn picture(ui: &Ui, rect: Rect, feed: &CameraFeedVm, view: ViewKey) {
    // The simulated picture's textures are freed once it is no longer drawn here.
    let rendered = Id::unique(ids::CAMERA_RENDERED).with(view.0);
    let was_rendered = ui.data(|d| d.get_temp::<bool>(rendered)).unwrap_or(false);
    let renders = matches!(feed.picture, CameraPictureVm::Simulated(_));
    if was_rendered != renders {
        ui.data_mut(|d| d.insert_temp(rendered, renders));
        if !renders {
            ui.painter().add(egui_wgpu::Callback::new_paint_callback(rect, Forget(view)));
        }
    }
    match &feed.picture {
        CameraPictureVm::None => {}
        CameraPictureVm::Frame(frame) => {
            let Some(texture) = frame_texture(ui, view, frame) else { return };
            let size = Vec2::new(frame.width as f32, frame.height as f32);
            let scale = (rect.width() / size.x).min(rect.height() / size.y);
            let shown = Rect::from_center_size(rect.center(), size * scale);
            let uv = Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
            ui.painter().image(texture.id(), shown, uv, theme::IMAGE_TINT);
        }
        CameraPictureVm::Simulated(simulated) => {
            let width = (rect.height() * simulated.aspect.max(0.01)).min(rect.width());
            let shown = Rect::from_center_size(rect.center(), Vec2::new(width, rect.height()));
            simulated_picture(ui, shown, simulated, view);
        }
    }
}

/// Frees a simulated picture's textures and view on the GPU; draws nothing.
struct Forget(ViewKey);

impl CallbackTrait for Forget {
    fn prepare(
        &self,
        _device: &wgpu::Device,
        _queue: &wgpu::Queue,
        _screen: &ScreenDescriptor,
        _encoder: &mut wgpu::CommandEncoder,
        resources: &mut CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        if let Some(gpu) = resources.get_mut::<ViewerGpu>() {
            gpu.forget_offscreen(self.0);
        }
        Vec::new()
    }

    fn paint(
        &self,
        _info: egui::PaintCallbackInfo,
        _pass: &mut wgpu::RenderPass<'static>,
        _resources: &CallbackResources,
    ) {
    }
}

/// The stream's picture `frame` as a texture, uploaded again only when a new picture comes.
fn frame_texture(ui: &Ui, view: ViewKey, frame: &Arc<CameraFrame>) -> Option<TextureHandle> {
    #[derive(Clone)]
    struct Uploaded {
        frame: Arc<CameraFrame>,
        texture: TextureHandle,
    }
    let id = Id::unique(ids::CAMERA_FRAME).with(view.0);
    let held = ui.data(|d| d.get_temp::<Uploaded>(id));
    if let Some(held) = &held
        && Arc::ptr_eq(&held.frame, frame)
    {
        return Some(held.texture.clone());
    }
    let size = [usize::try_from(frame.width).ok()?, usize::try_from(frame.height).ok()?];
    if !frame.is_consistent() {
        return None;
    }
    let image = ColorImage::from_rgba_unmultiplied(size, &frame.rgba);
    let texture = match held {
        Some(mut held) => {
            held.texture.set(image, TextureOptions::LINEAR);
            held.texture
        }
        None => ui.ctx().load_texture("camera frame", image, TextureOptions::LINEAR),
    };
    ui.data_mut(|d| d.insert_temp(id, Uploaded { frame: Arc::clone(frame), texture: texture.clone() }));
    Some(texture)
}

/// Asks egui-wgpu to render the simulator's camera into `rect`.
fn simulated_picture(ui: &Ui, rect: Rect, vm: &SimulatedCameraVm, view: ViewKey) {
    let t = theme::tokens(ui.ctx());
    let ppp = ui.ctx().pixels_per_point();
    let px = |points: f32| (points * ppp).round().max(1.0) as u32;
    let size_px = [px(rect.width()), px(rect.height())];
    let aspect = rect.width() / rect.height().max(1.0);
    let mut palette = theme::palette(&t);
    let [r, g, b, a] = t.camera_background.to_srgba_unmultiplied();
    palette.background = Rgba::new(r, g, b, a);
    let lens = Lens {
        eye: Vec3::from_array(vm.eye),
        target: Vec3::from_array(vm.target),
        up: Vec3::Z,
        fov_y: vm.fov_for(aspect),
    };
    let callback = SimulatedCallback {
        view,
        scene: Arc::clone(&vm.scene),
        lens,
        look: Look {
            palette,
            show_rapids: false,
            style: vm.style,
            rig: LightRig::default(),
            light_outlines: None,
        },
        live: vm.live,
        size_px,
        ppp,
    };
    ui.painter().add(egui_wgpu::Callback::new_paint_callback(rect, callback));
}

/// One frame of the simulator's camera, held until egui-wgpu paints.
struct SimulatedCallback {
    view: ViewKey,
    scene: Arc<Scene>,
    lens: Lens,
    look: Look,
    live: LiveOverlay,
    size_px: [u32; 2],
    ppp: f32,
}

impl CallbackTrait for SimulatedCallback {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        _screen: &ScreenDescriptor,
        _encoder: &mut wgpu::CommandEncoder,
        resources: &mut CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        let Some(gpu) = resources.get_mut::<ViewerGpu>() else { return Vec::new() };
        let input = OffscreenInput {
            scene: &self.scene,
            camera: OffscreenCamera::Lens(self.lens),
            look: &self.look,
            live: &self.live,
            size_px: self.size_px,
            pixels_per_point: self.ppp,
        };
        match gpu.render_offscreen_to(device, queue, self.view, &input) {
            Ok(commands) => vec![commands],
            Err(error) => {
                log::warn!("The simulated camera could not be drawn: {error}");
                Vec::new()
            }
        }
    }

    fn paint(
        &self,
        _info: egui::PaintCallbackInfo,
        pass: &mut wgpu::RenderPass<'static>,
        resources: &CallbackResources,
    ) {
        if let Some(gpu) = resources.get::<ViewerGpu>() {
            gpu.paint_offscreen(self.view, pass);
        }
    }
}

/// How a feed button is shaped.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum FeedShape {
    /// A small square icon button.
    Square,
    /// The picture's middle button: round, with a large icon.
    Round,
}

/// The middle button's size.
pub(crate) const FEED_ROUND: f32 = widgets::OVERLAY_ROUND;

/// A button on the feed for `action` at `rect` (`CameraFeedButton`: an overlay button), led by a
/// spinner while `spinning`, else `icon` unless the action has its own; enabled as the action is,
/// its reason or what it does as the tooltip. A click emits its commands.
pub(crate) fn feed_button(
    ui: &mut Ui,
    rect: Rect,
    icon_id: IconId,
    shape: FeedShape,
    spinning: bool,
    action: &ActionVm,
    out: &mut Intents,
) -> Response {
    let lead = match spinning {
        true => widgets::ButtonLead::Spinner,
        false => widgets::ButtonLead::Icon(action.icon().unwrap_or(icon_id)),
    };
    let look = match shape {
        FeedShape::Round => widgets::ButtonLook::OverlayRound,
        FeedShape::Square => widgets::ButtonLook::Overlay,
    };
    let response = ui
        .scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
            ui.add_enabled_ui(action.enabled(), |ui| {
                widgets::icon_button_look(
                    ui,
                    lead,
                    action.label(),
                    ButtonVariant::Secondary,
                    look,
                    ButtonSize::Sm,
                )
            })
            .inner
        })
        .inner;
    if response.clicked() {
        out.extend(action.commands().cloned());
    }
    widgets::tooltip(response, action.icon_tip(), RectAlign::BOTTOM)
}
