//! The app's fonts (`assets/fonts`, SIL OFL 1.1): Space Grotesk for text, in its regular and
//! medium weights, and Space Mono for code and for the digits of values. egui's own fonts
//! are behind them for anything they lack.

use std::sync::Arc;

use egui::{Context, FontData, FontDefinitions, FontFamily, FontId};

const GROTESK: &[u8] = include_bytes!("../../../../assets/fonts/SpaceGrotesk-Regular.ttf");
const GROTESK_MEDIUM: &[u8] = include_bytes!("../../../../assets/fonts/SpaceGrotesk-Medium.ttf");
const SPACE_MONO: &[u8] = include_bytes!("../../../../assets/fonts/SpaceMono-Regular.ttf");

/// The family of medium-weight text (buttons, labels, titles).
const MEDIUM: &str = "medium";

/// Installs the fonts.
pub fn install(ctx: &Context) {
    let mut fonts = FontDefinitions::default();
    for (name, bytes) in [("display", GROTESK), ("display-medium", GROTESK_MEDIUM), ("mono", SPACE_MONO)] {
        fonts.font_data.insert(name.into(), Arc::new(FontData::from_static(bytes)));
    }
    let fallbacks = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let mono_fallbacks = fonts.families.get(&FontFamily::Monospace).cloned().unwrap_or_default();
    let family = |first: &str, rest: &[String]| {
        std::iter::once(first.to_owned()).chain(rest.iter().cloned()).collect::<Vec<_>>()
    };
    fonts.families.insert(FontFamily::Proportional, family("display", &fallbacks));
    fonts.families.insert(FontFamily::Name(MEDIUM.into()), family("display-medium", &fallbacks));
    fonts.families.insert(FontFamily::Monospace, family("mono", &mono_fallbacks));
    if let Some(symbols) = system_symbols() {
        fonts.font_data.insert("symbols".into(), Arc::new(FontData::from_static(symbols)));
        for list in fonts.families.values_mut() {
            list.push("symbols".into());
        }
    }
    ctx.set_fonts(fonts);
}

/// The system's symbol font, for the menus' key symbols (⌘ ⇧ ⌥), which the app's fonts lack.
/// Read once, the first time fonts are set; only macOS shows them.
fn system_symbols() -> Option<&'static [u8]> {
    static SYMBOLS: std::sync::OnceLock<Option<Vec<u8>>> = std::sync::OnceLock::new();
    SYMBOLS
        .get_or_init(|| {
            if !cfg!(target_os = "macos") {
                return None;
            }
            const PATH: &str = "/System/Library/Fonts/Apple Symbols.ttf";
            match std::fs::read(PATH) {
                Ok(bytes) => Some(bytes),
                Err(e) => {
                    log::warn!("The menus' key symbols have no font ({PATH}: {e})");
                    None
                }
            }
        })
        .as_deref()
}

/// Text at `size` points.
pub fn regular(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

/// Medium-weight text at `size` points.
pub fn medium(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(MEDIUM.into()))
}

/// Space Mono at `size` points: what the digits of a value are drawn in (see
/// [`crate::widgets::numeric_text`]).
pub fn mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
}

/// The type scale, in points.
pub mod size {
    /// Badges and small buttons.
    pub const XXS: f32 = 10.0;
    /// Most of the UI.
    pub const XS: f32 = 12.0;
    /// Card titles.
    pub const SM: f32 = 14.0;
    /// A page's heading: the device's name.
    pub const BASE: f32 = 16.0;
    /// A fact's or a grid's caption, uppercase.
    pub const CAPTION: f32 = 10.4;
    /// A readout's value and its axis letter: the Device page's work position.
    pub const DRO_LG: f32 = 20.0;
    /// A readout three to a row, in a flow's panel.
    pub const DRO_SM: f32 = 18.0;
}
