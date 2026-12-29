//! Toolpath moves on the GPU: every move one instance with its kind (paths.wgsl). A program's
//! moves are split into chunks no larger than a buffer may be; a chunk's draw tells the shader
//! its first move, so instance index + first = move index. Shared between views, by the identity
//! of the `from` array.

use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use openspindle_scene::{MoveKind, Toolpath};
use wgpu::util::DeviceExt;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct MoveInstance {
    start: [f32; 3],
    end: [f32; 3],
    kind: u32,
}

/// The kind slots: rapid, feed, arc, probe, plunge, retract, link.
fn kind_slot(kind: MoveKind) -> u32 {
    match kind {
        MoveKind::Rapid => 0,
        MoveKind::Feed => 1,
        MoveKind::Arc => 2,
        MoveKind::Probe => 3,
        MoveKind::Plunge => 4,
        MoveKind::Retract => 5,
        MoveKind::Link => 6,
    }
}

/// The largest chunk of moves, bytes, whatever larger buffers the device allows: one huge
/// allocation fails sooner than a few smaller ones.
const CHUNK_BYTES: u64 = 128 << 20;

/// Consecutive moves in one buffer: moves `first..first + count` of the program.
pub(crate) struct MoveChunk {
    pub buffer: wgpu::Buffer,
    pub first: u32,
    pub count: u32,
}

/// One program's moves on the GPU, and the arrays they came from (held, so their address, the
/// cache's key, is never reused while the entry lives).
pub(crate) struct MoveBuffer {
    from: Arc<[[f32; 3]]>,
    to: Arc<[[f32; 3]]>,
    kind: Arc<[MoveKind]>,
    pub chunks: Vec<MoveChunk>,
    pub count: u32,
}

/// How many moves a chunk holds on `device`.
fn chunk_moves(device: &wgpu::Device) -> usize {
    let bytes = device.limits().max_buffer_size.min(CHUNK_BYTES);
    let moves = bytes / size_of::<MoveInstance>() as u64;
    usize::try_from(moves).unwrap_or(usize::MAX).max(1)
}

impl MoveBuffer {
    pub fn new(device: &wgpu::Device, path: &Toolpath) -> Self {
        // Instance indices are u32: moves past that are not drawn.
        let n = path.len().min(u32::MAX as usize);
        let per_chunk = chunk_moves(device);
        let mut moves = Vec::with_capacity(n.min(per_chunk));
        let chunks = (0..n)
            .step_by(per_chunk)
            .map(|first| {
                let end = (first + per_chunk).min(n);
                moves.clear();
                moves.extend((first..end).map(|i| MoveInstance {
                    start: path.from[i],
                    end: path.to[i],
                    kind: kind_slot(path.kind[i]),
                }));
                let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("viewer moves"),
                    contents: bytemuck::cast_slice(&moves),
                    usage: wgpu::BufferUsages::VERTEX,
                });
                // In range: both are at most n, which fits a u32.
                MoveChunk { buffer, first: first as u32, count: (end - first) as u32 }
            })
            .collect();
        Self {
            from: path.from.clone(),
            to: path.to.clone(),
            kind: path.kind.clone(),
            chunks,
            count: n as u32,
        }
    }

    /// Whether it holds `path`'s moves.
    pub fn holds(&self, path: &Toolpath) -> bool {
        Arc::ptr_eq(&self.from, &path.from)
            && Arc::ptr_eq(&self.to, &path.to)
            && Arc::ptr_eq(&self.kind, &path.kind)
    }
}

/// The cache key of a toolpath's moves: the address of its `from` array.
pub(crate) fn key(path: &Toolpath) -> usize {
    Arc::as_ptr(&path.from) as *const [f32; 3] as usize
}
