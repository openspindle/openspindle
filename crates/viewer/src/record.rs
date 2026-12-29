//! A view's frame as `prepare` records it: the draws in order and their uniform blocks.

use std::collections::HashMap;
use std::ops::Range;

use openspindle_mesh::Rgba;
use openspindle_scene::{Mat4, Palette, VisualStyle};

use crate::frame::edge_bias;
use crate::lights::metal_offsets;
use crate::overlays::{OverlayDraw, OverlayOp};
use crate::paths::MoveBuffer;
use crate::uniforms::{self, EdgeDraw, GridDraw, LineDraw, PathDraw, SolidDraw};
use crate::view::{Shape, SolidItem, ViewGpu};
use crate::{AHEAD, COMING_OPACITY, DIMMED, HOVER_TINT, PATH_WIDTH, RAPID_OPACITY};
use crate::{RenderInput, cones, grid};

#[derive(Clone, Copy)]
pub(crate) enum LineSource {
    /// The overlay segments but the work origin's axes.
    Overlays,
    /// The work origin's axes: over everything but the tools (and entry cones) in front.
    Axes,
    /// The key lights' outlines, while the look asks for them.
    Lights,
}

/// How a draw of lines meets the depth buffer.
#[derive(Clone, Copy)]
pub(crate) enum LinePass {
    /// Over everything.
    Over,
    /// Hidden by nearer surfaces.
    Tested,
    /// Their depth alone, over everything.
    Depth,
}

/// One draw `paint` records; `slot` is its uniform block's offset in the view's draw buffer.
pub(crate) enum Op {
    Background {
        slot: u32,
    },
    /// The reference grid (grid.rs).
    Grid {
        slot: u32,
    },
    Solid {
        shape: Shape,
        transparent: bool,
        slot: u32,
    },
    Lines {
        source: LineSource,
        pass: LinePass,
        slot: u32,
    },
    /// A solid's edges.
    Edges {
        shape: Shape,
        slot: u32,
    },
    /// A chunk of a toolpath's moves (`MoveBuffer::chunks[chunk]`): `count` instances, and the
    /// live pass's, in the chunk's own numbering.
    Path {
        key: usize,
        chunk: usize,
        count: u32,
        slot: u32,
        live: Option<(u32, Range<u32>)>,
    },
    Overlay(OverlayOp),
    /// A toolpath's cones (an index into `Scene::toolpaths`).
    Cones {
        path: usize,
        slot: u32,
    },
}

/// A draw of the id pass: a chunk of a toolpath's moves.
pub(crate) struct IdOp {
    pub(crate) key: usize,
    pub(crate) chunk: usize,
    pub(crate) count: u32,
    pub(crate) slot: u32,
}

/// A draw's uniform block.
pub(crate) enum Block {
    Grid(GridDraw),
    Line(LineDraw),
    Edge(EdgeDraw),
    Path(PathDraw),
    Solid(SolidDraw),
    Overlay(OverlayDraw),
    Cone(cones::ConeDraw),
}

impl Block {
    pub(crate) fn bytes(&self) -> &[u8] {
        match self {
            Self::Grid(b) => bytemuck::bytes_of(b),
            Self::Line(b) => bytemuck::bytes_of(b),
            Self::Edge(b) => bytemuck::bytes_of(b),
            Self::Path(b) => bytemuck::bytes_of(b),
            Self::Solid(b) => bytemuck::bytes_of(b),
            Self::Overlay(b) => bytemuck::bytes_of(b),
            Self::Cone(b) => bytemuck::bytes_of(b),
        }
    }
}

pub(crate) fn mat(m: Mat4) -> uniforms::Mat {
    m.to_cols_array_2d()
}

impl ViewGpu {
    /// This frame's draws in order, and their uniform blocks (in slot order, `stride` apart): the
    /// background, opaque solids, the grid, their edges, transparent solids back to front and
    /// their edges, toolpaths, overlays.
    ///
    /// Everything goes into the view's recorder, whose buffers are reused from frame to frame;
    /// with `draw_ids`, the id pass's draws too.
    pub(crate) fn record(
        &mut self,
        input: &RenderInput<'_>,
        moves: &HashMap<usize, MoveBuffer>,
        stride: u64,
        draw_ids: bool,
    ) {
        let (look, live, camera) = (input.look, input.live, input.camera);
        let palette = &look.palette;
        let mut r = std::mem::take(&mut self.recorder);
        r.clear(stride);
        let identity = || Block::Line(LineDraw { model: mat(Mat4::IDENTITY), params: [0.0; 4] });

        // The background's block is unused: the pipeline layout wants one bound.
        let slot = r.block(identity());
        r.ops.push(Op::Background { slot });

        let forward = -camera.back();
        let eye = camera.eye();
        let solids = &self.solids;
        // The solid picked in the view or selected keeps its colour and finish, and the others are
        // dimmed; a pick no solid has (a toolpath's) dims none.
        let selected = live.highlight.filter(|&pick| solids.iter().any(|s| s.pick == Some(pick)));
        let chosen = |s: &SolidItem| selected.is_some() && s.pick == selected;
        let dimming = |s: &SolidItem| match (selected.is_some() && s.pick != selected, s.transparent) {
            (true, true) => DIMMED,
            (true, false) => (DIMMED.0, 1.0),
            (false, _) => (0.0, 1.0),
        };
        r.opaque.extend((0..solids.len()).filter(|&i| !solids[i].transparent));
        r.transparent.extend((0..solids.len()).filter(|&i| solids[i].transparent));
        let depth = |i: usize| (solids[i].centre - eye).dot(forward);
        r.transparent.sort_by(|&a, &b| depth(b).total_cmp(&depth(a)));
        let solid_block = |s: &SolidItem| {
            // Hovered: tinted towards the highlight colour.
            let hovered = s.pick.is_some() && s.pick == live.hover && !chosen(s);
            let (metallic, roughness) = metal_offsets(s.metallic, s.roughness, &look.rig);
            let c = if hovered { s.colour.lerp(palette.highlight, HOVER_TINT) } else { s.colour };
            let (towards, opacity) = dimming(s);
            let [red, green, blue, _] = c.to_linear_f32();
            // Its parts' own colours are tinted in the shader as the finish's colour is here.
            let [tint_red, tint_green, tint_blue, _] = palette.highlight.to_linear_f32();
            let [emission_red, emission_green, emission_blue, _] = s.emission.to_linear_f32();
            Block::Solid(SolidDraw {
                model: mat(s.transform),
                normal_matrix: mat(s.transform.inverse().transpose()),
                albedo: [red, green, blue, f32::from(s.colour.a) / 255.0 * opacity],
                params: [metallic, roughness, towards, if s.own_colours { 1.0 } else { 0.0 }],
                tint: [tint_red, tint_green, tint_blue, if hovered { HOVER_TINT } else { 0.0 }],
                coat: [s.clearcoat, s.clearcoat_roughness, 0.0, 0.0],
                emission: [emission_red, emission_green, emission_blue, 0.0],
            })
        };
        // A transform that flattens a solid draws nothing.
        let drawable = |s: &SolidItem| s.transform.determinant().abs() > f32::EPSILON;

        for k in 0..r.opaque.len() {
            let s = &solids[r.opaque[k]];
            if drawable(s) {
                let slot = r.block(solid_block(s));
                r.ops.push(Op::Solid { shape: s.shape, transparent: false, slot });
            }
        }
        // The axes' depth, so that the tools hide them where they are nearer; the axes themselves
        // are drawn near the end.
        let slot = r.block(identity());
        r.ops.push(Op::Lines { source: LineSource::Axes, pass: LinePass::Depth, slot });
        self.extras.record_tool(&mut r, input);
        if let Some(grid) = grid::draw(&input.scene.grid, camera, palette, input.target) {
            let slot = r.block(Block::Grid(grid));
            r.ops.push(Op::Grid { slot });
        }
        let edges_style = look.style == VisualStyle::Edges;
        let bias = edge_bias(camera);
        // Edges in the Edges style only, selected or not.
        let edged = |s: &SolidItem| drawable(s) && edges_style && s.edges;
        let edge_block = |s: &SolidItem| {
            let (towards, opacity) = dimming(s);
            Block::Edge(EdgeDraw {
                model: mat(s.transform),
                normal_matrix: mat(s.transform.inverse().transpose()),
                params: [bias, towards, 1.0 - opacity, 0.0],
                colour: [0.0; 4],
            })
        };
        for k in 0..r.opaque.len() {
            let s = &solids[r.opaque[k]];
            if edged(s) {
                let slot = r.block(edge_block(s));
                r.ops.push(Op::Edges { shape: s.shape, slot });
            }
        }
        // A see-through solid's edges go over it, so that its faces don't dim the near ones.
        for k in 0..r.transparent.len() {
            let s = &solids[r.transparent[k]];
            if drawable(s) {
                let slot = r.block(solid_block(s));
                r.ops.push(Op::Solid { shape: s.shape, transparent: true, slot });
                if edged(s) {
                    let slot = r.block(edge_block(s));
                    r.ops.push(Op::Edges { shape: s.shape, slot });
                }
            }
        }

        self.extras.record_ghosts(&mut r, input, moves);
        self.extras.record_suppressed(&mut r, input, moves);
        let ppp = input.target.pixels_per_point.max(0.25);
        // The id pass numbers the moves of all the view's toolpaths in turn.
        let mut first_number = 0u64;
        let total = self.paths.iter().map(|p| p.count).fold(0u32, u32::saturating_add);
        for (index, path) in self.paths.iter().enumerate() {
            let first = first_number;
            first_number += u64::from(path.count);
            if draw_ids {
                r.firsts.push(first);
            }
            let Some(buffer) = moves.get(&path.key).filter(|_| path.count > 0) else { continue };
            // Picked in the view: drawn as selected moves are, more opaque.
            let highlighted = path.pick.is_some() && path.pick == live.highlight;
            let opacity = if highlighted { path.selected_opacity } else { path.opacity };
            let to_i32 = |v: u32| i32::try_from(v.min(path.count)).unwrap_or(i32::MAX);
            let (skipped, revealed, current, fraction, ahead_end) = match live.playback {
                Some(play) if play.toolpath == index => {
                    let (current, fraction) =
                        play.current.map_or((-1, 0.0), |c| (to_i32(c.index), c.fraction));
                    let revealed = to_i32(play.revealed);
                    (play.skipped, revealed, current, fraction.clamp(0.0, 1.0), to_i32(play.ahead_end))
                }
                _ => (0, -1, -1, 0.0, 0),
            };
            let base = PathDraw {
                placement: mat(path.placement),
                kind_colour: kind_colours(palette, opacity),
                ahead_colour: palette.path_ahead.faded(AHEAD.0).to_srgb_f32(),
                widths: [path_width(ppp), (AHEAD.1 * ppp).max(1.0), COMING_OPACITY, fraction],
                play: [if look.show_rapids { 0 } else { 1 }, revealed, current, ahead_end],
                pass: [0; 4],
            };
            // The live pass: the move under way and the path ahead, from the current move on.
            let live_end = ahead_end.max(current + 1).min(to_i32(path.count));
            let live =
                (current >= 0 && live_end > current).then(|| current.unsigned_abs()..live_end.unsigned_abs());
            for (c, chunk) in buffer.chunks.iter().enumerate() {
                let slot = r.block(Block::Path(PathDraw { pass: [0, chunk.first, skipped, 0], ..base }));
                let chunk_end = chunk.first + chunk.count;
                let live_pass = live
                    .as_ref()
                    .map(|l| l.start.max(chunk.first)..l.end.min(chunk_end))
                    .filter(|l| l.start < l.end)
                    .map(|l| {
                        let slot = r.block(Block::Path(PathDraw { pass: [1, chunk.first, 0, 0], ..base }));
                        (slot, l.start - chunk.first..l.end - chunk.first)
                    });
                r.ops.push(Op::Path { key: path.key, chunk: c, count: chunk.count, slot, live: live_pass });
                if draw_ids {
                    // Ids past u32 wrap: such a program draws them, but picks among the wrong moves.
                    let number = first as u32;
                    let slot =
                        r.block(Block::Path(PathDraw { pass: [2, chunk.first, number, total], ..base }));
                    r.id_ops.push(IdOp { key: path.key, chunk: c, count: chunk.count, slot });
                }
            }
        }

        self.cones.record(&mut r, input);
        self.extras.record_ranges(&mut r, input, &self.path_keys, moves);
        // Over everything but what wrote a nearer depth since theirs: the tools and the entry
        // cones.
        let slot =
            r.block(Block::Line(LineDraw { model: mat(Mat4::IDENTITY), params: [bias, 0.0, 0.0, 0.0] }));
        r.ops.push(Op::Lines { source: LineSource::Axes, pass: LinePass::Tested, slot });
        let slot = r.block(identity());
        r.ops.push(Op::Lines { source: LineSource::Overlays, pass: LinePass::Over, slot });
        if self.lights.count > 0 {
            let slot = r.block(identity());
            r.ops.push(Op::Lines { source: LineSource::Lights, pass: LinePass::Over, slot });
        }
        self.extras.record_marks(&mut r, input);
        self.recorder = r;
    }
}

/// The paths shader's colour of each move kind slot (paths.rs `kind_slot`), at `opacity`.
pub(crate) fn kind_colours(palette: &Palette, opacity: f32) -> [[f32; 4]; 8] {
    let made = |c: Rgba| c.faded(opacity).to_srgb_f32();
    [
        palette.rapid.faded(RAPID_OPACITY * opacity).to_srgb_f32(),
        made(palette.feed),
        made(palette.feed),
        made(palette.probe_path),
        made(palette.plunge),
        made(palette.retract),
        made(palette.link),
        [0.0; 4],
    ]
}

/// A toolpath's width in pixels, at `ppp` pixels a point.
pub(crate) fn path_width(ppp: f32) -> f32 {
    (PATH_WIDTH * ppp).max(1.0)
}

/// A view's frame as `prepare` records it: the draws in order and their uniform blocks, packed
/// `stride` apart as the draw buffer takes them. Its buffers are cleared, not freed, each frame,
/// so a steady frame allocates nothing.
#[derive(Default)]
pub(crate) struct Recorder {
    pub(crate) ops: Vec<Op>,
    /// The id pass's draws, and the view-wide number of each toolpath's first move.
    pub(crate) id_ops: Vec<IdOp>,
    pub(crate) firsts: Vec<u64>,
    pub(crate) bytes: Vec<u8>,
    /// The solids' indices: opaque, and transparent from the farthest to the nearest.
    pub(crate) opaque: Vec<usize>,
    pub(crate) transparent: Vec<usize>,
    pub(crate) stride: u64,
}

impl Recorder {
    pub(crate) fn clear(&mut self, stride: u64) {
        self.ops.clear();
        self.id_ops.clear();
        self.firsts.clear();
        self.bytes.clear();
        self.opaque.clear();
        self.transparent.clear();
        self.stride = stride;
    }

    /// Adds `block`; its offset in the draw buffer.
    pub(crate) fn block(&mut self, block: Block) -> u32 {
        let offset = self.bytes.len();
        self.bytes.extend_from_slice(block.bytes());
        self.bytes.resize(offset + self.stride as usize, 0);
        u32::try_from(offset).unwrap_or(u32::MAX)
    }

    /// How many blocks it holds.
    pub(crate) fn slots(&self) -> u64 {
        self.bytes.len() as u64 / self.stride.max(1)
    }
}
