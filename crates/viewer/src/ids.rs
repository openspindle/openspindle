//! Picking toolpath moves on the GPU: a view's moves drawn again into an id image (each pixel
//! the move drawn there last, 0 where none is), read back once the view holds still, so hovering
//! a program of millions of moves looks at the few drawn near the pointer instead of all of them.
//! The ids only say which moves to test: the exact test on screen decides (`scene::pick_with`).

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use crate::uniforms::Mat;

/// The id image's format: a move's id, its view-wide number + 1.
pub(crate) const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R32Uint;
/// The id pass's depth: its number, so the first of overlapping moves keeps a pixel.
pub(crate) const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

const WAITING: u8 = 0;
const MAPPED: u8 = 1;
const FAILED: u8 = 2;

/// What an id image shows: drawn again when any of it changes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct IdKey {
    pub view_proj: Mat,
    pub viewport: [u32; 2],
    /// The address of the scene's toolpaths.
    pub toolpaths: usize,
    pub show_rapids: bool,
}

/// An id image read back.
struct IdImage {
    width: u32,
    height: u32,
    ids: Vec<u32>,
}

/// An id image on its way back.
struct Readback {
    buffer: wgpu::Buffer,
    width: u32,
    height: u32,
    bytes_per_row: u32,
    state: Arc<AtomicU8>,
}

enum Image {
    Waiting(Readback),
    Ready(IdImage),
    Failed,
}

/// A view's id image: for which frame, the first view-wide number of each toolpath's moves, and
/// the image itself as far as it has come.
pub(crate) struct Ids {
    key: IdKey,
    firsts: Vec<u64>,
    image: Image,
}

/// The moves drawn near a pixel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MovesNear {
    /// (toolpath, move) pairs, each once.
    Found(Vec<(usize, u32)>),
    /// The view's ids for this frame are not drawn or not back yet: ask for them
    /// (`RenderInput::draw_ids`) and look again next frame.
    Pending,
    /// The GPU cannot say (the image could not be read back, or there is no viewer): test
    /// every move.
    Unavailable,
}

impl Ids {
    /// Starts reading `texture` (`width` × `height` ids) back: records the copy into `encoder`,
    /// which must be submitted before [`Ids::map`].
    pub fn read(
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        texture: &wgpu::Texture,
        key: IdKey,
        firsts: Vec<u64>,
    ) -> Self {
        let [width, height] = key.viewport;
        let bytes_per_row =
            (width * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("viewer ids read back"),
            size: u64::from(bytes_per_row) * u64::from(height),
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(bytes_per_row),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        );
        let readback =
            Readback { buffer, width, height, bytes_per_row, state: Arc::new(AtomicU8::new(WAITING)) };
        Self { key, firsts, image: Image::Waiting(readback) }
    }

    /// After the copy is submitted: asks for the buffer to be mapped.
    pub fn map(&self) {
        if let Image::Waiting(r) = &self.image {
            let state = r.state.clone();
            r.buffer.slice(..).map_async(wgpu::MapMode::Read, move |result| {
                state.store(if result.is_ok() { MAPPED } else { FAILED }, Ordering::Release);
            });
        }
    }

    pub fn key(&self) -> IdKey {
        self.key
    }

    /// The moves whose ids are within `radius` pixels of `at` (pixels from the view's top
    /// left), once the image for `key` is back; `device` is polled for it.
    pub fn near(&mut self, device: &wgpu::Device, key: &IdKey, at: [f32; 2], radius: f32) -> MovesNear {
        if self.key != *key {
            return MovesNear::Pending;
        }
        if let Image::Waiting(r) = &self.image {
            if r.state.load(Ordering::Acquire) == WAITING {
                // Not blocking: a mapping finished since the last poll calls back now.
                let _ = device.poll(wgpu::PollType::Poll);
            }
            let next = match r.state.load(Ordering::Acquire) {
                MAPPED => r.take(),
                FAILED => Image::Failed,
                _ => return MovesNear::Pending,
            };
            self.image = next;
        }
        let image = match &self.image {
            Image::Ready(image) => image,
            Image::Failed | Image::Waiting(_) => return MovesNear::Unavailable,
        };
        let (x0, x1) = span(at[0], radius, image.width);
        let (y0, y1) = span(at[1], radius, image.height);
        let mut found = Vec::new();
        for y in y0..y1 {
            let row = y as usize * image.width as usize;
            for &id in &image.ids[row + x0 as usize..row + x1 as usize] {
                if id != 0 && found.last() != Some(&id) {
                    found.push(id);
                }
            }
        }
        found.sort_unstable();
        found.dedup();
        MovesNear::Found(found.into_iter().filter_map(|id| self.decode(id)).collect())
    }

    /// The toolpath and move of an id.
    fn decode(&self, id: u32) -> Option<(usize, u32)> {
        let number = u64::from(id.checked_sub(1)?);
        let toolpath = self.firsts.partition_point(|&first| first <= number).checked_sub(1)?;
        let first = self.firsts.get(toolpath)?;
        Some((toolpath, u32::try_from(number - first).ok()?))
    }
}

impl Readback {
    /// The mapped image, row padding dropped; the buffer is unmapped.
    fn take(&self) -> Image {
        let Ok(bytes) = self.buffer.slice(..).get_mapped_range() else { return Image::Failed };
        let row_bytes = self.width as usize * 4;
        let mut ids = Vec::with_capacity(self.width as usize * self.height as usize);
        for row in bytes.chunks_exact(self.bytes_per_row as usize) {
            ids.extend(row[..row_bytes].as_chunks::<4>().0.iter().map(|b| u32::from_le_bytes(*b)));
        }
        drop(bytes);
        self.buffer.unmap();
        Image::Ready(IdImage { width: self.width, height: self.height, ids })
    }
}

/// The pixels within `radius` of `at` along one side `size` long.
fn span(at: f32, radius: f32, size: u32) -> (u32, u32) {
    let clamp = |v: f32| v.clamp(0.0, size as f32) as u32;
    (clamp((at - radius).floor()), clamp((at + radius).ceil() + 1.0))
}
