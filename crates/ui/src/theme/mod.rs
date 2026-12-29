//! The theme: the app's design tokens, egui's style from them, the viewer's palette and the
//! fonts. The tokens in use live in the context's data, so every widget reads the same ones.

mod fonts;
mod metrics;
mod palette;
mod style;
mod tokens;

pub use fonts::{install as install_fonts, medium, mono, regular, size};
pub use metrics::{
    CONTROL_HEIGHT, ControlSize, OVERLAY_INSET, duration, icon, line, media, opacity, pad, pad_edges, pad_xy,
    space, stroke, width,
};
pub use palette::{edge, light_outline, palette, viewer_background};
pub use style::style;
pub use tokens::{IMAGE_TINT, Radii, Tokens, over, rgb};

use egui::{Context, Theme};

use crate::ids;

/// The tokens applied last (light until a theme is applied).
pub fn tokens(ctx: &Context) -> Tokens {
    ctx.data(|d| d.get_temp::<Tokens>(egui::Id::unique(ids::TOKENS))).unwrap_or(Tokens::LIGHT)
}

/// Makes `theme` the one shown: its tokens into the context's data, its style into egui.
pub fn apply(ctx: &Context, theme: Theme) {
    apply_following(ctx, theme, false);
}

/// [`apply`]; `follow_system` leaves the window's appearance to the system's, so that a change
/// of the system's theme reaches the app (`Context::system_theme`). Pinning it to `theme` would
/// keep the window, and so what the system reports of it, on that theme.
pub fn apply_following(ctx: &Context, theme: Theme, follow_system: bool) {
    let t = Tokens::of(theme);
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique(ids::TOKENS), t));
    for each in [Theme::Light, Theme::Dark] {
        ctx.set_style_of(each, style(&Tokens::of(each)));
    }
    match follow_system {
        true => ctx.set_theme(egui::ThemePreference::System),
        false => ctx.set_theme(theme),
    }
}
