//! A probing strategy's picture, rendered offscreen through the viewer in
//! egui-wgpu's paint callback as the simulated camera is (`pages/device/camera.rs`): once per
//! picture and theme, into a picture of its own that each frame then stretches over its rect.
//! A picture the dialog stops showing is freed the pass after; while no dialog shows any, the
//! last shown stay, to show again without rendering. Until its scene is made,
//! the strategy's icon shows.

use std::collections::HashMap;
use std::sync::Arc;

use egui::{Color32, CornerRadius, Id, Mesh, Painter, Rect, Shape, Stroke, StrokeKind, Vec2};
use egui_wgpu::{CallbackResources, CallbackTrait, ScreenDescriptor, wgpu};
use openspindle_mesh::Rgba;
use openspindle_present::{ImageVm, PICTURE, PICTURE_SCALE, PictureLooks, StrategyPictureVm, picture_look};
use openspindle_scene::{LiveOverlay, Look, OrbitCamera, Palette, Scene};
use openspindle_viewer::{OffscreenCamera, OffscreenInput, ViewKey, ViewerGpu};

use crate::{ids, theme, widgets};

/// The views pictures render under, apart from the window's and the camera's: the picture's id
/// with its theme in the lowest bit.
const VIEWS: u64 = 0x5354_0000_0000_0000;
const VIEW_ID: u64 = 0x0000_ffff_ffff_fffe;
/// How many passes a made scene is kept for, should the pass that drew it be discarded.
const KEEP_SCENE: u64 = 4;
/// How much of the viewer's edge colour the parts' edges take, faint: in the dark theme, and the
/// light.
const EDGE_DARK: f32 = 0.55;
const EDGE_LIGHT: f32 = 0.3;
/// How many segments a rounded corner's cover takes.
const CORNER_STEPS: usize = 12;

/// A picture's scene, the camera it is seen from and its look, to render once.
type Made = (Arc<Scene>, OrbitCamera, Look);

/// The pictures drawn, by view: the pass each was last shown in, and its scene while it is new.
#[derive(Clone, Default)]
struct Pictures {
    /// The pass any picture was last shown in.
    last: u64,
    /// Whether that pass followed one that showed pictures too.
    continuous: bool,
    shown: HashMap<u64, u64>,
    made: HashMap<u64, (Made, u64)>,
}

/// How a picture's corners are rounded: their radii, and the colour behind the picture there
/// (what its card or panel shows), which its corners are covered in.
#[derive(Clone, Copy)]
pub(crate) struct Corners {
    pub radius: CornerRadius,
    pub behind: Color32,
}

/// Draws the strategy's picture in `rect` on the bg-muted it stands on, else (no scene yet, or
/// none) `fallback` on it, its corners rounded as `corners` says.
pub(crate) fn show(
    painter: &Painter,
    rect: Rect,
    picture: Option<&StrategyPictureVm>,
    fallback: &ImageVm,
    corners: Corners,
) {
    let t = theme::tokens(painter.ctx());
    painter.rect_filled(rect, corners.radius, t.muted);
    match picture {
        Some(picture) => show_picture(painter, rect, picture),
        None => widgets::paint_image(painter, rect, fallback),
    }
    round(painter, rect, corners);
}

/// Covers what of `rect` lies outside its rounded corners in the colour behind it, and its rim
/// with a thin line of it, so that the corners come out smooth.
fn round(painter: &Painter, rect: Rect, Corners { radius, behind }: Corners) {
    const STEPS: usize = CORNER_STEPS;
    let mut mesh = Mesh::default();
    let corners = [
        (rect.left_top(), f32::from(radius.nw), Vec2::new(1.0, 1.0), 180.0_f32),
        (rect.right_top(), f32::from(radius.ne), Vec2::new(-1.0, 1.0), 270.0),
        (rect.right_bottom(), f32::from(radius.se), Vec2::new(-1.0, -1.0), 0.0),
        (rect.left_bottom(), f32::from(radius.sw), Vec2::new(1.0, -1.0), 90.0),
    ];
    for (corner, r, inward, from) in corners {
        if r <= 0.0 {
            continue;
        }
        let centre = corner + inward * r;
        let first = u32::try_from(mesh.vertices.len()).unwrap_or(u32::MAX);
        mesh.colored_vertex(corner, behind);
        for step in 0..=STEPS {
            let angle = (from + 90.0 * step as f32 / STEPS as f32).to_radians();
            mesh.colored_vertex(centre + Vec2::angled(angle) * r, behind);
        }
        for step in 0..STEPS as u32 {
            mesh.add_triangle(first, first + 1 + step, first + 2 + step);
        }
    }
    painter.add(Shape::mesh(mesh));
    painter.rect_stroke(rect, radius, Stroke::new(theme::stroke::BORDER, behind), StrokeKind::Inside);
}

/// A picture's colours in the theme `t`: the card's bg-muted under it, and the viewer's edges
/// faint.
pub(crate) fn palette(t: &theme::Tokens) -> Palette {
    let mut palette = theme::palette(t);
    let [r, g, b, a] = t.muted.to_srgba_unmultiplied();
    palette.background = Rgba::new(r, g, b, a);
    palette.background_top = palette.background;
    let faint = match t.dark {
        true => EDGE_DARK,
        false => EDGE_LIGHT,
    };
    palette.edge = palette.edge.with_alpha(u8::MAX).faded(faint);
    palette
}

/// The looks Home's and the model cards' pictures are drawn in, in the light and the dark theme.
pub fn picture_looks() -> PictureLooks {
    PictureLooks {
        light: picture_look(palette(&theme::Tokens::LIGHT)),
        dark: picture_look(palette(&theme::Tokens::DARK)),
    }
}

fn show_picture(painter: &Painter, rect: Rect, picture: &StrategyPictureVm) {
    let make = |palette: &Palette| picture.render(palette);
    show_scene(painter, rect, VIEWS | (picture.id & VIEW_ID), PICTURE, &make);
}

/// A scene's picture in `rect`, rendered offscreen once per `view` (its namespace and id; the
/// theme goes in its lowest bit) at `size` points, as the strategies' pictures are: `make` makes
/// its scene and camera in the theme's palette while it is new.
pub(crate) fn show_scene(
    painter: &Painter,
    rect: Rect,
    view: u64,
    size: [f32; 2],
    make: &dyn Fn(&Palette) -> (Scene, OrbitCamera),
) {
    let view = ViewKey((view & !1) | u64::from(theme::tokens(painter.ctx()).dark));
    let pass = painter.ctx().cumulative_pass_nr();
    let id = Id::unique(ids::STRATEGY_PICTURES);
    // Those the pass before showed others but not them are freed: another theme or probe. After
    // passes without pictures (the dialog closed), those shown again are kept.
    let (stale, known) = painter.ctx().data_mut(|d| {
        let pictures = d.get_temp_mut_or_default::<Pictures>(id);
        let previous = pass.saturating_sub(1);
        if pictures.last != pass {
            pictures.continuous = pictures.last == previous;
        }
        let stale: Vec<u64> = match pictures.continuous {
            true => pictures.shown.iter().filter(|&(_, &at)| at < previous).map(|(&key, _)| key).collect(),
            false => Vec::new(),
        };
        for key in &stale {
            pictures.shown.remove(key);
            pictures.made.remove(key);
        }
        (stale, pictures.shown.contains_key(&view.0))
    });
    for key in stale {
        painter.add(egui_wgpu::Callback::new_paint_callback(rect, Forget(ViewKey(key))));
    }
    let made = (!known).then(|| {
        let palette = palette(&theme::tokens(painter.ctx()));
        let (scene, camera) = make(&palette);
        (Arc::new(scene), camera, picture_look(palette))
    });
    let render = painter.ctx().data_mut(|d| {
        let pictures = d.get_temp_mut_or_default::<Pictures>(id);
        if let Some(made) = made {
            pictures.made.insert(view.0, (made, pass));
        }
        pictures.made.retain(|_, (_, at)| *at + KEEP_SCENE >= pass);
        pictures.shown.insert(view.0, pass);
        pictures.last = pass;
        pictures.made.get(&view.0).map(|(made, _)| made.clone())
    });
    painter.add(egui_wgpu::Callback::new_paint_callback(rect, PictureCallback { view, render, size }));
}

/// A picture's frame: rendered first while its scene is new and the viewer has no picture of
/// it, then stretched over the rect.
struct PictureCallback {
    view: ViewKey,
    render: Option<Made>,
    /// The picture's size, points.
    size: [f32; 2],
}

impl CallbackTrait for PictureCallback {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        _screen: &ScreenDescriptor,
        _encoder: &mut wgpu::CommandEncoder,
        resources: &mut CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        let Some(gpu) = resources.get_mut::<ViewerGpu>() else { return Vec::new() };
        let Some((scene, camera, look)) = &self.render else { return Vec::new() };
        if gpu.offscreen_view(self.view).is_some() {
            return Vec::new();
        }
        let input = OffscreenInput {
            scene,
            camera: OffscreenCamera::Orbit(*camera),
            look,
            live: &LiveOverlay::default(),
            size_px: self.size.map(|points| (points * PICTURE_SCALE) as u32),
            pixels_per_point: PICTURE_SCALE,
        };
        match gpu.render_offscreen_to(device, queue, self.view, &input) {
            Ok(commands) => vec![commands],
            Err(error) => {
                log::warn!("A picture could not be drawn: {error}");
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

/// Frees a picture no longer shown; draws nothing.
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
