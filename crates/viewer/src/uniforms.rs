//! The uniform blocks as the shaders declare them (shaders/*.wgsl): plain `repr(C)` structs of
//! 16-byte vectors, so their layout needs no padding.

use bytemuck::{Pod, Zeroable};

pub(crate) type Mat = [[f32; 4]; 4];

/// The view's frame uniform (common.wgsl's `Frame`).
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct FrameUniform {
    pub view_proj: Mat,
    pub eye: [f32; 4],
    pub back: [f32; 4],
    pub viewport: [f32; 2],
    pub ppp: f32,
    pub edge_bias: f32,
    pub background: [f32; 4],
    pub background_top: [f32; 4],
    pub hover: [u32; 4],
    pub highlight: [u32; 4],
    pub sky: [f32; 4],
    pub ground: [f32; 4],
    pub key_dir: [f32; 4],
    pub key_colour: [f32; 4],
    pub fill_dir: [f32; 4],
    pub fill_colour: [f32; 4],
    pub style_colour: [[f32; 4]; crate::lines::STYLES],
    pub style_width: [[f32; 4]; crate::lines::WIDTHS],
    pub key_pos: [[f32; 4]; 3],
    pub key_width: [[f32; 4]; 3],
    pub key_height: [[f32; 4]; 3],
    pub key_light: [[f32; 4]; 3],
    pub shading: [f32; 4],
}

/// lines.wgsl's `LineDraw`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct LineDraw {
    pub model: Mat,
    pub params: [f32; 4],
}

/// edges.wgsl's `EdgeDraw`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct EdgeDraw {
    pub model: Mat,
    pub normal_matrix: Mat,
    pub params: [f32; 4],
    pub colour: [f32; 4],
}

/// paths.wgsl's `PathDraw`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct PathDraw {
    pub placement: Mat,
    pub kind_colour: [[f32; 4]; 8],
    pub ahead_colour: [f32; 4],
    pub widths: [f32; 4],
    pub play: [i32; 4],
    pub pass: [u32; 4],
}

/// solids.wgsl's `SolidDraw`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct SolidDraw {
    pub model: Mat,
    pub normal_matrix: Mat,
    pub albedo: [f32; 4],
    pub params: [f32; 4],
    pub tint: [f32; 4],
    pub coat: [f32; 4],
    pub emission: [f32; 4],
}

/// grid.wgsl's `GridDraw`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct GridDraw {
    pub origin: [f32; 4],
    pub bounds: [f32; 4],
    pub fade: [f32; 4],
    pub toward: [f32; 4],
    pub spacing: [f32; 4],
    pub params: [f32; 4],
    pub minor: [f32; 4],
    pub major: [f32; 4],
    pub axis_x: [f32; 4],
    pub axis_y: [f32; 4],
}

/// The largest per-draw block: each draw's slot in the view's draw buffer is at least this.
pub(crate) const DRAW_BLOCK: u64 = 256;

const _: () = assert!(size_of::<LineDraw>() as u64 <= DRAW_BLOCK);
const _: () = assert!(size_of::<EdgeDraw>() as u64 <= DRAW_BLOCK);
const _: () = assert!(size_of::<SolidDraw>() as u64 <= DRAW_BLOCK);
const _: () = assert!(size_of::<PathDraw>() as u64 <= DRAW_BLOCK);
const _: () = assert!(size_of::<SolidDraw>() as u64 <= DRAW_BLOCK);
const _: () = assert!(size_of::<GridDraw>() as u64 <= DRAW_BLOCK);
