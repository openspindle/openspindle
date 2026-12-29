//! Tokens → the viewer's palette, as the viewer resolves it from the theme
//! The colours that are not theme tokens are the same in both themes.

use egui::Color32;
use openspindle_mesh::Rgba;
use openspindle_scene::Palette;

use super::tokens::{Tokens, over};

/// The colour of the viewer's container: Prepare's muted colour at 20 % over the background (the
/// viewer clears to transparent, so the container shows through).
pub fn viewer_background(t: &Tokens) -> Color32 {
    over(t.background, t.muted, 0.2)
}

/// The cool slate over the viewer's background at its top, and how strongly, in the dark theme.
const SLATE_DARK: (u32, f32) = (0x5a6675, 0.3);
/// [`SLATE_DARK`] in the light theme.
const SLATE_LIGHT: (u32, f32) = (0x9aabbd, 0.35);

/// red-500: the path ahead of the tool and a touch-off point.
const RED_500: u32 = 0xef4444;

/// orange-500: the key lights' outlines while the lighting panel is open.
const ORANGE_500: u32 = 0xff6900;

/// The colour the 3D view outlines its key lights in while the lighting panel is open.
pub fn light_outline() -> Rgba {
    Rgba::hex(ORANGE_500)
}

/// Near black, as CAD programs draw a model's edges.
const EDGE: u32 = 0x14181c;

/// A model's edges ([`EDGE`]) at `opacity`: the viewer's, and a picture's fainter ones.
pub fn edge(opacity: f32) -> Rgba {
    Rgba::hex(EDGE).faded(opacity)
}

/// The viewer's background at its top: the container's colour with a cool slate over it, the
/// gradient CAD and CAM programs draw behind a model.
fn viewer_background_top(t: &Tokens) -> Color32 {
    let (slate, opacity) = if t.dark { SLATE_DARK } else { SLATE_LIGHT };
    let [_, r, g, b] = u32::to_be_bytes(slate);
    over(viewer_background(t), Color32::from_rgb(r, g, b), opacity)
}

/// The green of the moves into the material and between cuts (a plunge, a link).
fn in_material() -> Rgba {
    Rgba::hex(0x2ee82e)
}

pub fn palette(t: &Tokens) -> Palette {
    let primary = rgba(t.primary);
    Palette {
        background: rgba(viewer_background(t)),
        background_top: rgba(viewer_background_top(t)),
        // A CAD program's grid: faint minor lines, brighter major ones, and the X and Y axes in
        // the app's axis colours, softened to guides, see-through over the background's gradient.
        grid: if t.dark { Rgba::hex(0x8b95a3).faded(0.22) } else { Rgba::hex(0x5d6b7a).faded(0.16) },
        grid_major: if t.dark { Rgba::hex(0xaab3bf).faded(0.5) } else { Rgba::hex(0x4a5868).faded(0.36) },
        grid_axis_x: rgba(t.axis_x).faded(0.55),
        grid_axis_y: rgba(t.axis_y).faded(0.55),
        cut: primary,
        path_ahead: Rgba::hex(RED_500),
        // Moves light and luminous, as CAM programs draw them, in both themes: they lie on the
        // dark bed and in the stock.
        rapid: Rgba::hex(0xffad14),
        probe_path: Rgba::hex(0x1fe06b),
        highlight: primary,
        edge: edge(0.85),
        // Bright, so that they read over the dark bed (red, green and blue 400).
        axis_x: Rgba::hex(0xff6467),
        axis_y: Rgba::hex(0x05df72),
        axis_z: Rgba::hex(0x51a2ff),
        bounds: primary.lerp(Rgba::hex(0xe39a2d), 0.7),
        outline: primary,
        selection: primary,
        // The selection's colour, lighter: what a click would select, before it does.
        hover: primary.lerp(Rgba::WHITE, 0.45),
        sample: Rgba::hex(0xfacc15),
        contact: Rgba::hex(RED_500),
        glow: Rgba::hex(0xd946ef),
        suppressed: rgba(t.muted_foreground),
        error: rgba(t.warning),
        warning: rgba(t.amber),
        // Grey, as CAD programs draw a point.
        point_border: Rgba::hex(0x8a9099),
        tool_shaft: rgba(t.tool_shaft),
        // As CAM programs colour moves, fully saturated so that they read over the grey stock
        // and the dark bed: cuts blue; into the material, between cuts and out of it green (out
        // of it yellower), apart from the probe moves' green.
        feed: Rgba::hex(0x1f86ff),
        plunge: in_material(),
        retract: Rgba::hex(0xb8f526),
        link: in_material(),
        path_entry: Rgba::hex(0xff6b6b),
        path_exit: Rgba::hex(0x4ade80),
    }
}

/// An opaque token as the scene's colour.
fn rgba(c: Color32) -> Rgba {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    Rgba::new(r, g, b, a)
}
