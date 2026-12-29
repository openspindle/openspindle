//! A tool drawn from its dimensions (P09): the solid of revolution its view model outlines,
//! shaded across its width so it reads as a turned part, as the tool library's pictures do.

use egui::{Color32, Mesh, Painter, Pos2, Rect, Shape};
use openspindle_present::ToolPictureVm;

use crate::theme;

/// The room around the tool: its width and length are drawn this much larger than the tool.
const ROOM_ACROSS: f32 = 1.08;
const ROOM_ALONG: f32 = 1.04;
/// A picture framed on the cutting end shows this many shank diameters of the shank above it.
const SHANK_SHOWN: f32 = 1.5;

/// How much of a tool a picture shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolFrame {
    /// Tip to top.
    Whole,
    /// The cutting end, its shoulder and the start of the shank: a small picture.
    Cutting,
}

/// The light across a turned part: from all around, from the front, from the left, at most.
const AMBIENT: f32 = 0.5;
const FRONT: f32 = 0.55;
const LEFT: f32 = 0.12;
const BRIGHTEST: f32 = 1.15;

/// Draws what `frame` shows of `picture`, to scale, fitted and centred in `rect`, its tip at the
/// bottom. The parts are shaded across their width so they read as turned solids: the flutes in
/// the cut colour, the shaft in metal grey.
pub fn paint_tool(painter: &Painter, rect: Rect, picture: &ToolPictureVm, frame: ToolFrame) {
    let t = theme::tokens(painter.ctx());
    let shown = match frame {
        ToolFrame::Whole => picture.length,
        ToolFrame::Cutting => (picture.shank_start + SHANK_SHOWN * 2.0 * picture.shank).min(picture.length),
    };
    let width = 2.0 * picture.radius.max(f32::EPSILON) * ROOM_ACROSS;
    let height = shown.max(f32::EPSILON) * ROOM_ALONG;
    let scale = (rect.width() / width).min(rect.height() / height);
    let axis = rect.center().x;
    let bottom = rect.center().y + shown * scale / 2.0;
    let shaft = t.tool_shaft;
    let mut mesh = Mesh::default();
    for part in &picture.parts {
        let base = match part.cutting {
            true => t.primary,
            false => shaft,
        };
        for pair in part.outline.windows(2) {
            let [[r0, h0], [r1, h1]] = [pair[0], pair[1]];
            band(&mut mesh, axis, bottom, scale, (r0, h0), (r1, h1), base);
        }
    }
    let clip = painter.with_clip_rect(rect);
    clip.add(Shape::mesh(mesh));
}

/// Columns across a band of the solid, from -1 (left) to 1 (right).
const COLUMNS: usize = 16;

/// One band of a solid of revolution between two outline points, as a strip of shaded quads.
fn band(mesh: &mut Mesh, axis: f32, bottom: f32, scale: f32, a: (f32, f32), b: (f32, f32), base: Color32) {
    let start = mesh.vertices.len() as u32;
    for i in 0..=COLUMNS {
        let u = -1.0 + 2.0 * i as f32 / COLUMNS as f32;
        let colour = shade(base, u);
        mesh.colored_vertex(Pos2::new(axis + u * a.0 * scale, bottom - a.1 * scale), colour);
        mesh.colored_vertex(Pos2::new(axis + u * b.0 * scale, bottom - b.1 * scale), colour);
    }
    for i in 0..COLUMNS as u32 {
        let k = start + 2 * i;
        mesh.add_triangle(k, k + 1, k + 2);
        mesh.add_triangle(k + 1, k + 3, k + 2);
    }
}

/// The colour at `u` across a cylinder, lit from the front and a little from the left.
fn shade(base: Color32, u: f32) -> Color32 {
    let facing = (1.0 - u * u).max(0.0).sqrt();
    let light = (AMBIENT + FRONT * facing - LEFT * u).clamp(0.0, BRIGHTEST);
    let channel = |c: u8| ((c as f32 * light).round().clamp(0.0, 255.0)) as u8;
    Color32::from_rgb(channel(base.r()), channel(base.g()), channel(base.b()))
}
