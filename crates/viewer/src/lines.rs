//! Line segments as the line shader takes them (lines.wgsl). Colours and widths come from the
//! frame uniform, indexed by each segment's style, so a theme change never re-uploads a segment.
//! The grid's slots (0 and 1) are kept, though the grid has its own shader (grid.wgsl).

use bytemuck::{Pod, Zeroable};
use openspindle_mesh::Rgba;
use openspindle_scene::{LineStyle, Palette, PickId, Segment};
use wgpu::util::DeviceExt;

/// The palette's line styles in their shader slots, from slot 2 on: 0 and 1 are the grid's.
const SLOTTED: [LineStyle; 13] = [
    LineStyle::AxisX,
    LineStyle::AxisY,
    LineStyle::AxisZ,
    LineStyle::Bounds,
    LineStyle::Outline,
    LineStyle::Selection,
    LineStyle::Sample,
    LineStyle::Contact,
    LineStyle::Suppressed,
    LineStyle::Error,
    LineStyle::Warning,
    LineStyle::PointBorder,
    LineStyle::Hover,
];
const FIRST_SLOTTED: usize = 2;
/// The edges' slot (edges.wgsl's `EDGE`), then a segment's own colour (the shaders' `CUSTOM`).
const EDGE: usize = FIRST_SLOTTED + SLOTTED.len();
const CUSTOM: usize = EDGE + 1;
/// How many style slots the shader has.
pub(crate) const STYLES: usize = CUSTOM + 1;
/// How many vectors the styles' widths take, four a vector.
pub(crate) const WIDTHS: usize = STYLES.div_ceil(4);

/// The grid's lines' width in points.
const GRID_WIDTH: f32 = 1.0;

/// One segment, as the line shader's instance attributes.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct LineInstance {
    start: [f32; 3],
    end: [f32; 3],
    custom: [f32; 4],
    /// Style, pick id low and high words, whether it has a pick id.
    info: [u32; 4],
}

impl LineInstance {
    fn new(start: [f32; 3], end: [f32; 3], style: u32, custom: [f32; 4], pick: Option<PickId>) -> Self {
        let [lo, hi, has] = pick_words(pick);
        Self { start, end, custom, info: [style, lo, hi, has] }
    }

    pub fn overlay(segment: &Segment) -> Self {
        let (style, custom) = style_slot(segment.style);
        Self::new(segment.start.to_array(), segment.end.to_array(), style, custom, segment.pick)
    }
}

/// A style's slot in the frame's style colours, and the colour of its own (sRGB-encoded; none
/// but for `Custom`).
pub(crate) fn style_slot(style: LineStyle) -> (u32, [f32; 4]) {
    match style {
        LineStyle::Custom(c) => (CUSTOM as u32, c.to_srgb_f32()),
        style => {
            let slot = SLOTTED.iter().position(|slotted| *slotted == style);
            (slot.map_or(CUSTOM, |slot| FIRST_SLOTTED + slot) as u32, [0.0; 4])
        }
    }
}

/// A pick id as the shaders compare it: low word, high word, whether there is one.
pub(crate) fn pick_words(pick: Option<PickId>) -> [u32; 3] {
    match pick {
        // The id's two 32-bit halves.
        Some(PickId(id)) => [id as u32, (id >> 32) as u32, 1],
        None => [0, 0, 0],
    }
}

/// Segments on the GPU, uploaded once.
pub(crate) struct LineBuffer {
    pub buffer: Option<wgpu::Buffer>,
    pub count: u32,
}

impl LineBuffer {
    pub fn new(device: &wgpu::Device, label: &str, lines: &[LineInstance]) -> Self {
        if lines.is_empty() {
            return Self::empty();
        }
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some(label),
            contents: bytemuck::cast_slice(lines),
            usage: wgpu::BufferUsages::VERTEX,
        });
        Self { buffer: Some(buffer), count: u32::try_from(lines.len()).unwrap_or(u32::MAX) }
    }

    pub const fn empty() -> Self {
        Self { buffer: None, count: 0 }
    }
}

/// The styles' colours (sRGB-encoded) in shader slot order; the edges' are drawn by the edge
/// shader (edges.wgsl).
pub(crate) fn style_colours(p: &Palette) -> [[f32; 4]; STYLES] {
    let mut colours = [Rgba::TRANSPARENT; STYLES];
    colours[0] = p.grid;
    colours[1] = p.grid_major;
    for (slot, style) in SLOTTED.iter().enumerate() {
        colours[FIRST_SLOTTED + slot] = p.colour(*style);
    }
    colours[EDGE] = p.edge;
    colours.map(Rgba::to_srgb_f32)
}

/// A line style's width in points. The shaders keep each at least a pixel wide.
pub(crate) fn width(style: LineStyle) -> f32 {
    match style {
        LineStyle::AxisX | LineStyle::AxisY | LineStyle::AxisZ => 1.5,
        LineStyle::Bounds | LineStyle::Outline | LineStyle::Sample | LineStyle::PointBorder => 1.1,
        LineStyle::Selection
        | LineStyle::Hover
        | LineStyle::Contact
        | LineStyle::Error
        | LineStyle::Warning => 1.5,
        LineStyle::Suppressed => 0.75,
        LineStyle::Custom(_) => 1.1,
    }
}

/// The styles' widths in points, four a vector; `edge` is the edges'.
pub(crate) fn style_widths(edge: f32) -> [[f32; 4]; WIDTHS] {
    let mut widths = [width(LineStyle::Custom(Rgba::TRANSPARENT)); STYLES];
    widths[0] = GRID_WIDTH;
    widths[1] = GRID_WIDTH;
    for (slot, style) in SLOTTED.iter().enumerate() {
        widths[FIRST_SLOTTED + slot] = width(*style);
    }
    widths[EDGE] = edge;
    let mut packed = [[0.0; 4]; WIDTHS];
    for (slot, width) in widths.into_iter().enumerate() {
        packed[slot / 4][slot % 4] = width;
    }
    packed
}
