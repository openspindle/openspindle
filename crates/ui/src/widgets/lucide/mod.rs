//! The lucide icons (`IconId`), drawn from lucide's own SVG data (ISC licence, `LICENSE` here):
//! strokes 2 units wide on the 24-unit view box, with round caps and joins, as `lucide-react`
//! draws them.
//!
//! An icon is drawn once per pixel size and stroke into a coverage mask (each pixel's distance
//! to the flattened strokes, so caps and joins come out round and overlaps never darken), kept
//! as a texture in the context's data. Each frame then paints one tinted quad, so any colour,
//! translucent ones included, costs nothing more.

mod data;
mod svg;

use std::collections::HashMap;

use egui::{
    Color32, ColorImage, Context, Id, Mesh, Painter, Pos2, Rect, Response, Sense, TextureHandle, TextureId,
    TextureOptions, Ui, Vec2, emath::Rot2,
};
use openspindle_present::IconId;

use crate::theme::{duration, icon};

/// The largest mask drawn, in pixels; bigger icons are scaled up from it.
const MAX_PIXELS: u16 = 512;

/// Where the masks live in the context's data.
const CACHE: &str = "widgets.lucide";

/// (icon, side in pixels, stroke in hundredths of a unit)
type Key = (IconId, u16, u16);

#[derive(Clone, Default)]
struct Cache {
    masks: HashMap<Key, TextureHandle>,
}

/// An icon on its own, `size` points square, in `colour`.
pub fn lucide(ui: &mut Ui, icon: IconId, size: f32, colour: Color32) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    paint_lucide(ui.painter(), rect, icon, colour);
    response
}

/// Paints `icon` centred in `rect`, as large as its smaller side.
pub fn paint_lucide(painter: &Painter, rect: Rect, icon: IconId, colour: Color32) {
    paint_lucide_with(painter, rect, icon, colour, icon::STROKE, 0.0);
}

/// [`paint_lucide`] with a `stroke` width in view-box units (`stroke-[2.5]` is 2.5) and turned by
/// `rotation` radians about its centre (a spinner).
pub fn paint_lucide_with(
    painter: &Painter,
    rect: Rect,
    icon: IconId,
    colour: Color32,
    stroke: f32,
    rotation: f32,
) {
    let side = rect.width().min(rect.height());
    let ppp = painter.pixels_per_point();
    if side <= 0.0 || !painter.is_visible() {
        return;
    }
    let pixels = (side * ppp).round().clamp(1.0, f32::from(MAX_PIXELS)) as u16;
    let Some(texture) = mask(painter.ctx(), icon, pixels, stroke) else { return };
    // On whole pixels, so the mask's pixels land on the screen's (a mask at its largest is
    // stretched to the side instead).
    let size = match side * ppp > f32::from(MAX_PIXELS) {
        true => Vec2::splat(side),
        false => Vec2::splat(f32::from(pixels) / ppp),
    };
    let min = rect.center() - size / 2.0;
    let min = Pos2::new((min.x * ppp).round() / ppp, (min.y * ppp).round() / ppp);
    let at = Rect::from_min_size(min, size);
    let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
    let mut mesh = Mesh::with_texture(texture);
    mesh.add_rect_with_uv(at, uv, colour);
    if rotation != 0.0 {
        mesh.rotate(Rot2::from_angle(rotation), at.center());
    }
    painter.add(mesh);
}

/// A spinner (`Spinner`: `Loader2Icon animate-spin`, a turn each [`duration::SPIN`]), `size`
/// points square.
pub fn lucide_spinner(ui: &mut Ui, size: f32, colour: Color32) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    paint_spinner(ui, rect, colour);
    response
}

/// Paints a spinner into `rect` and asks for the next frame.
pub fn paint_spinner(ui: &Ui, rect: Rect, colour: Color32) {
    let time = ui.input(|i| i.time);
    let turn = ((time / duration::SPIN).fract() as f32) * std::f32::consts::TAU;
    paint_lucide_with(ui.painter(), rect, IconId::LoaderCircle, colour, icon::STROKE, turn);
    ui.ctx().request_repaint();
}

/// The mask of `icon` at `pixels` square, drawn the first time it is asked for.
fn mask(ctx: &Context, icon: IconId, pixels: u16, stroke: f32) -> Option<TextureId> {
    let key: Key = (icon, pixels, (stroke * 100.0).round().clamp(1.0, 2000.0) as u16);
    let id = Id::unique(CACHE);
    let known = ctx.data_mut(|d| d.get_temp_mut_or_default::<Cache>(id).masks.get(&key).map(|t| t.id()));
    if known.is_some() {
        return known;
    }
    let image = rasterize(icon, usize::from(pixels), f32::from(key.2) / 100.0);
    let name = format!("lucide-{}-{pixels}-{}", icon.name(), key.2);
    let handle = ctx.load_texture(name, image, TextureOptions::LINEAR);
    let texture = handle.id();
    ctx.data_mut(|d| d.get_temp_mut_or_default::<Cache>(id).masks.insert(key, handle));
    Some(texture)
}

/// `icon`'s strokes as white at their coverage, `n` pixels square.
fn rasterize(icon: IconId, n: usize, stroke: f32) -> ColorImage {
    let scale = n as f32 / icon::VIEW_BOX;
    // Chords within a third of a pixel of the curve.
    let tolerance = 0.75 / scale;
    let mut lines = Vec::new();
    for el in data::elements(icon) {
        svg::flatten(el, tolerance, &mut lines);
    }
    let half = stroke * scale / 2.0;
    // Each pixel centre's squared distance to the nearest stroke.
    let mut nearest = vec![f32::INFINITY; n * n];
    for line in &lines {
        let at = |p: [f32; 2]| [p[0] * scale, p[1] * scale];
        let points = &line.points;
        match points.len() {
            0 => {}
            1 => stamp(&mut nearest, n, at(points[0]), at(points[0]), half),
            _ => {
                for pair in points.windows(2) {
                    stamp(&mut nearest, n, at(pair[0]), at(pair[1]), half);
                }
                if line.closed
                    && let (Some(&last), Some(&first)) = (points.last(), points.first())
                {
                    stamp(&mut nearest, n, at(last), at(first), half);
                }
            }
        }
    }
    let pixels = nearest
        .into_iter()
        .map(|d2| {
            let d = d2.sqrt();
            // The share of the pixel's width the stroke's band covers at this distance.
            let cover = ((d + half).min(0.5) - (d - half).max(-0.5)).clamp(0.0, 1.0);
            Color32::from_white_alpha((cover * 255.0).round() as u8)
        })
        .collect();
    ColorImage::new([n, n], pixels)
}

/// Lowers `nearest` to each pixel's squared distance to the segment `a`–`b` (pixels), around it.
fn stamp(nearest: &mut [f32], n: usize, a: [f32; 2], b: [f32; 2], half: f32) {
    let reach = half + 1.0;
    let range = |lo: f32, hi: f32| {
        let from = (lo - reach).floor().max(0.0) as usize;
        let to = ((hi + reach).ceil().max(0.0) as usize).min(n);
        from..to
    };
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let length2 = dx * dx + dy * dy;
    for y in range(a[1].min(b[1]), a[1].max(b[1])) {
        for x in range(a[0].min(b[0]), a[0].max(b[0])) {
            let (px, py) = (x as f32 + 0.5 - a[0], y as f32 + 0.5 - a[1]);
            let t = match length2 > 0.0 {
                true => ((px * dx + py * dy) / length2).clamp(0.0, 1.0),
                false => 0.0,
            };
            let (ex, ey) = (px - t * dx, py - t * dy);
            let d2 = ex * ex + ey * ey;
            if let Some(slot) = nearest.get_mut(y * n + x)
                && d2 < *slot
            {
                *slot = d2;
            }
        }
    }
}
