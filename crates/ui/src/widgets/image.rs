//! Images (`ImageVm`): the PNG bytes the view model carries (fetched by the app through the
//! assets port) are decoded once per key, off the UI thread, and drawn fitted into the space they
//! are given, with the view model's icon in their place until then, or when
//! there are no bytes or they do not decode; or covering it, with nothing until
//! then.
//!
//! A texture is made per size class
//! the image is drawn at (steps of about √2), resampled from the decoded pixels on the decode
//! pool too, so a large picture drawn small stays smooth without mipmaps, a resizing panel makes
//! no new texture each frame, and no frame waits on a resample: until it is done the picture is
//! drawn from a texture it already has.

use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, OnceLock};

use egui::epaint::RectShape;
use egui::{
    Color32, ColorImage, Context, CornerRadius, Id, Painter, Pos2, Rect, TextureHandle, TextureId,
    TextureOptions, Vec2,
};
use image::RgbaImage;
use openspindle_present::ImageVm;

use super::lucide::paint_lucide;
use crate::theme;

/// The size classes a texture is made at: its longest side, in pixels.
const CLASSES: &[u32] = &[16, 24, 32, 48, 64, 96, 128, 192, 256, 384, 512, 768, 1024, 1536, 2048];

/// Where the decoded images and their textures live in the context's data.
const CACHE: &str = "widgets.image";

/// A decode that a worker of the decode pool fills in.
type Pending = Arc<Mutex<Option<Option<Arc<RgbaImage>>>>>;

#[derive(Clone)]
enum Decode {
    Loading(Pending),
    Ready(Arc<RgbaImage>),
    Missing,
}

#[derive(Clone, Default)]
struct Cache {
    decoded: HashMap<String, Decode>,
    /// Per key, per size class.
    textures: HashMap<String, HashMap<u32, TextureHandle>>,
    /// The resamples on their way to a size class's texture, per key and class.
    resampled: HashMap<(String, u32), Pending>,
}

/// Paints `vm`'s image fitted into `rect`, centred; its fallback icon (muted, at most 16 points,
/// as the empty media draws it) until it is ready.
pub fn paint_image(painter: &Painter, rect: Rect, vm: &ImageVm) {
    let ctx = painter.ctx();
    match decoded(ctx, vm.key.as_str(), vm.bytes.as_ref()) {
        Some(pixels) => {
            let (w, h) = (pixels.width() as f32, pixels.height() as f32);
            if w <= 0.0 || h <= 0.0 {
                return;
            }
            let scale = (rect.width() / w).min(rect.height() / h);
            let fitted = Rect::from_center_size(rect.center(), Vec2::new(w, h) * scale);
            let longest = fitted.width().max(fitted.height()) * painter.pixels_per_point();
            let Some(texture) = texture(ctx, vm.key.as_str(), &pixels, longest) else { return };
            let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
            painter.image(texture, fitted, uv, theme::IMAGE_TINT);
        }
        None => {
            let t = theme::tokens(ctx);
            let side = rect.width().min(rect.height()).min(theme::icon::LG);
            paint_lucide(
                painter,
                Rect::from_center_size(rect.center(), Vec2::splat(side)),
                vm.fallback,
                t.muted_foreground,
            );
        }
    }
}

/// Paints `vm`'s image covering `rect`, centred, its corners rounded as
/// `radius`, tinted `tint`; nothing until it is decoded, or when it does not decode. An image
/// smaller than `rect` at one of its pixels to a pixel of the screen is drawn at that size in the
/// middle of `rect`, never stretched.
pub fn paint_image_cover(painter: &Painter, rect: Rect, vm: &ImageVm, radius: CornerRadius, tint: Color32) {
    let ctx = painter.ctx();
    let Some(pixels) = decoded(ctx, vm.key.as_str(), vm.bytes.as_ref()) else { return };
    let (w, h) = (pixels.width() as f32, pixels.height() as f32);
    if w <= 0.0 || h <= 0.0 || rect.width() <= 0.0 || rect.height() <= 0.0 {
        return;
    }
    let ppp = painter.pixels_per_point();
    let scale = (rect.width() / w).max(rect.height() / h).min(1.0 / ppp);
    let size = Vec2::new(w, h) * scale;
    let fills = size.x >= rect.width() - 0.01 && size.y >= rect.height() - 0.01;
    let shown = if fills { rect } else { Rect::from_center_size(rect.center(), size).intersect(rect) };
    // The part of the image that shows: all of it along a side that does not reach the edges.
    let uv = Rect::from_center_size(Pos2::new(0.5, 0.5), shown.size() / size);
    let Some(texture) = texture(ctx, vm.key.as_str(), &pixels, w.max(h) * scale * ppp) else { return };
    let radius = if fills { radius } else { CornerRadius::ZERO };
    painter.add(RectShape::filled(shown, radius, tint).with_texture(texture, uv));
}

/// The decoded pixels of `key`; starts decoding `bytes` the first time they are there.
fn decoded(ctx: &Context, key: &str, bytes: Option<&Arc<[u8]>>) -> Option<Arc<RgbaImage>> {
    let id = Id::unique(CACHE);
    let state = ctx.data_mut(|d| d.get_temp_mut_or_default::<Cache>(id).decoded.get(key).cloned());
    let next = match state {
        Some(Decode::Ready(pixels)) => return Some(pixels),
        Some(Decode::Missing) => return None,
        Some(Decode::Loading(pending)) => match pending.lock().ok().and_then(|mut slot| slot.take()) {
            Some(Some(pixels)) => Decode::Ready(pixels),
            Some(None) => Decode::Missing,
            None => return None,
        },
        // Without bytes (not fetched yet), nothing starts: asked again once they are there.
        None => start(ctx, key, bytes?.clone()),
    };
    let ready = match &next {
        Decode::Ready(pixels) => Some(pixels.clone()),
        Decode::Loading(_) | Decode::Missing => None,
    };
    ctx.data_mut(|d| d.get_temp_mut_or_default::<Cache>(id).decoded.insert(key.to_owned(), next));
    ready
}

/// How many threads decode images; the rest wait their turn on the queue.
const WORKERS: usize = 3;

/// Work for the pool: what it makes (decoded or resampled pixels, None where they do not
/// decode), where its result goes and whom to wake for it.
struct Job {
    work: Box<dyn FnOnce() -> Option<Arc<RgbaImage>> + Send>,
    slot: Pending,
    repaint: Context,
}

/// The decode pool's queue, its workers started the first time an image is decoded; None when no
/// thread could start.
fn pool() -> Option<&'static Sender<Job>> {
    static POOL: OnceLock<Option<Sender<Job>>> = OnceLock::new();
    POOL.get_or_init(|| {
        let (queue, jobs) = mpsc::channel::<Job>();
        let jobs = Arc::new(Mutex::new(jobs));
        let started = (0..WORKERS)
            .filter(|n| {
                let jobs = jobs.clone();
                let spawned =
                    std::thread::Builder::new().name(format!("image-decode-{n}")).spawn(move || work(&jobs));
                if let Err(e) = &spawned {
                    log::warn!("No image decoding thread {n} ({e})");
                }
                spawned.is_ok()
            })
            .count();
        (started > 0).then_some(queue)
    })
    .as_ref()
}

/// A worker: decodes the queue's jobs one after another until the queue is gone.
fn work(jobs: &Mutex<Receiver<Job>>) {
    loop {
        // The lock is held only while waiting for the next job, not while decoding it.
        let next = match jobs.lock() {
            Ok(jobs) => jobs.recv(),
            Err(_) => return,
        };
        let Ok(job) = next else { return };
        let result = (job.work)();
        if let Ok(mut slot) = job.slot.lock() {
            *slot = Some(result);
        }
        job.repaint.request_repaint();
    }
}

/// Queues `work` on the decode pool (runs it here, should it have no thread), for `key`.
fn queue(ctx: &Context, key: &str, work: Box<dyn FnOnce() -> Option<Arc<RgbaImage>> + Send>) -> Decode {
    let pending: Pending = Arc::new(Mutex::new(None));
    let job = Job { work, slot: pending.clone(), repaint: ctx.clone() };
    let unqueued = match pool() {
        Some(queue) => queue.send(job).err().map(|refused| refused.0),
        None => Some(job),
    };
    match unqueued {
        None => Decode::Loading(pending),
        Some(job) => {
            log::warn!("No thread to decode {key} on; decoding it here");
            match (job.work)() {
                Some(pixels) => Decode::Ready(pixels),
                None => Decode::Missing,
            }
        }
    }
}

/// Queues decoding `key`'s `bytes` on the decode pool.
fn start(ctx: &Context, key: &str, bytes: Arc<[u8]>) -> Decode {
    let owned = key.to_owned();
    queue(ctx, key, Box::new(move || decode(&owned, &bytes)))
}

fn decode(key: &str, bytes: &[u8]) -> Option<Arc<RgbaImage>> {
    match image::load_from_memory_with_format(bytes, image::ImageFormat::Png) {
        Ok(decoded) => Some(Arc::new(decoded.into_rgba8())),
        Err(e) => {
            log::warn!("Could not decode the image {key}: {e}");
            None
        }
    }
}

/// The texture of `key` for a longest side of `pixels`: its size class's, resampled on the decode
/// pool the first time that class is drawn; until then one it already has, else the full size.
fn texture(ctx: &Context, key: &str, decoded: &Arc<RgbaImage>, pixels: f32) -> Option<TextureId> {
    let full = decoded.width().max(decoded.height());
    let class = CLASSES.iter().copied().find(|&c| c as f32 >= pixels).unwrap_or(full).min(full);
    if class == 0 {
        return None;
    }
    let id = Id::unique(CACHE);
    let (known, other, pending) = ctx.data_mut(|d| {
        let cache = d.get_temp_mut_or_default::<Cache>(id);
        let sizes = cache.textures.get(key);
        let known = sizes.and_then(|sizes| sizes.get(&class)).map(|t| t.id());
        let other = sizes.and_then(|sizes| sizes.values().next()).map(|t| t.id());
        (known, other, cache.resampled.get(&(key.to_owned(), class)).cloned())
    });
    if known.is_some() {
        return known;
    }
    if class == full {
        return Some(keep_texture(ctx, key, class, colour_image(decoded)));
    }
    match pending {
        Some(pending) => match pending.lock().ok().and_then(|mut slot| slot.take()) {
            Some(Some(resampled)) => {
                ctx.data_mut(|d| {
                    d.get_temp_mut_or_default::<Cache>(id).resampled.remove(&(key.to_owned(), class))
                });
                Some(keep_texture(ctx, key, class, colour_image(&resampled)))
            }
            Some(None) | None => other.or_else(|| Some(keep_texture(ctx, key, full, colour_image(decoded)))),
        },
        None => {
            let scale = class as f32 / full as f32;
            let w = ((decoded.width() as f32 * scale).round() as u32).max(1);
            let h = ((decoded.height() as f32 * scale).round() as u32).max(1);
            let source = decoded.clone();
            let resample = move || {
                Some(Arc::new(image::imageops::resize(
                    &*source,
                    w,
                    h,
                    image::imageops::FilterType::CatmullRom,
                )))
            };
            match queue(ctx, key, Box::new(resample)) {
                Decode::Loading(pending) => {
                    ctx.data_mut(|d| {
                        d.get_temp_mut_or_default::<Cache>(id)
                            .resampled
                            .insert((key.to_owned(), class), pending)
                    });
                    other.or_else(|| Some(keep_texture(ctx, key, full, colour_image(decoded))))
                }
                Decode::Ready(resampled) => Some(keep_texture(ctx, key, class, colour_image(&resampled))),
                Decode::Missing => other,
            }
        }
    }
}

/// Makes `image` the texture of `key` at size class `class`.
fn keep_texture(ctx: &Context, key: &str, class: u32, image: ColorImage) -> TextureId {
    let handle = ctx.load_texture(format!("image-{key}-{class}"), image, TextureOptions::LINEAR);
    let texture = handle.id();
    ctx.data_mut(|d| {
        let cache = d.get_temp_mut_or_default::<Cache>(Id::unique(CACHE));
        cache.textures.entry(key.to_owned()).or_default().insert(class, handle);
    });
    texture
}

fn colour_image(pixels: &RgbaImage) -> ColorImage {
    let size = [pixels.width() as usize, pixels.height() as usize];
    ColorImage::from_rgba_unmultiplied(size, pixels.as_raw())
}
