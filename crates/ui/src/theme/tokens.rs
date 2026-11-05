//! The design tokens of the light and dark themes, resolved to sRGB.
//!
//! Each value is the oklch token converted to sRGB: OKLab to linear sRGB,
//! each channel clipped to 0–1, then sRGB-encoded and rounded to a byte. The tokens that fall
//! outside sRGB (destructive, warning, warning-foreground) are clipped the same way, which gives
//! `#e7000b` for red-600, `#ca3500` for orange-700, …

use egui::Color32;

/// The corner radii: a base of 7.2 pt and its multiples, rounded to whole points.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Radii {
    /// 0.6 × 7.2 = 4.32.
    pub sm: u8,
    /// Buttons and inputs: 0.8 × 7.2 = 5.76.
    pub md: u8,
    /// Cards and popovers: 7.2.
    pub lg: u8,
    /// 1.4 × 7.2 = 10.08.
    pub xl: u8,
}

const RADII: Radii = Radii { sm: 4, md: 6, lg: 7, xl: 10 };

/// One theme's colours, sRGB (egui's `Color32`, premultiplied where a token has alpha).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tokens {
    pub dark: bool,
    pub background: Color32,
    pub foreground: Color32,
    pub card: Color32,
    pub card_foreground: Color32,
    pub popover: Color32,
    pub popover_foreground: Color32,
    pub primary: Color32,
    pub primary_foreground: Color32,
    pub secondary: Color32,
    pub secondary_foreground: Color32,
    pub muted: Color32,
    pub muted_foreground: Color32,
    pub accent: Color32,
    pub accent_foreground: Color32,
    pub destructive: Color32,
    /// Text on a solid destructive fill (a destructive count): white, in both
    /// themes.
    pub destructive_foreground: Color32,
    pub warning: Color32,
    pub warning_foreground: Color32,
    /// What is known for sure (a reference's Known badge): green.
    pub success: Color32,
    /// What was measured (a reference's Measured badge): blue.
    pub info: Color32,
    pub border: Color32,
    pub input: Color32,
    pub ring: Color32,
    pub sidebar: Color32,
    pub sidebar_foreground: Color32,
    pub sidebar_border: Color32,
    pub sidebar_primary: Color32,
    pub sidebar_primary_foreground: Color32,
    /// A sidebar row's hover and selection.
    pub sidebar_accent: Color32,
    pub sidebar_accent_foreground: Color32,
    pub sidebar_ring: Color32,
    /// The UI's axis colours (X red, Y emerald, Z blue; the 600 shades in
    /// the light theme, the 400 in the dark): axis letters, jog buttons, the view cube's axes. The 3D
    /// scene's work-origin axes keep their own, darker colours (the palette's).
    pub axis_x: Color32,
    pub axis_y: Color32,
    pub axis_z: Color32,
    /// The dot before a stored anchor in the Device page's Anchors table; the same in both themes. The 3D view's anchor markers are
    /// [`Self::marker_anchor`].
    pub anchor: Color32,
    /// A height map's cells below zero and above it (blue-500 and amber-500
    /// in both themes, drawn translucent).
    pub height_below: Color32,
    pub height_above: Color32,
    /// Arranging's markers on something other than the item being moved (the same in both themes).
    pub marker_target: Color32,
    /// Arranging's markers on the device's stored anchors, and the anchor dots on the bed
    /// (the same in both themes).
    pub marker_anchor: Color32,
    /// The white rim around arranging's markers and their rings (each marker mixed
    /// with white, the same in both themes).
    pub marker_rim: Color32,
    /// A tool picture's shaft: metal, the same in both themes.
    pub tool_shaft: Color32,
    /// Behind the camera's picture, in both themes.
    pub camera_background: Color32,
    /// The camera icon over its status, in both themes.
    pub camera_status: Color32,
    /// The shadow of popovers, menus and the floating cards, in both themes.
    pub shadow_md: egui::epaint::Shadow,
    /// The shadow of overlay cards over the 3D view, in both themes.
    pub shadow_lg: egui::epaint::Shadow,
    /// amber-500, the same in both themes: a warning count, a problem's warning colour.
    pub amber: Color32,
    pub radius: Radii,
}

/// The tint an image is drawn with to show its own colours (egui's tint multiplies them).
pub const IMAGE_TINT: Color32 = Color32::WHITE;

/// neutral-950: oklch(14.5% 0 0).
const NEUTRAL_950: Color32 = Color32::from_rgb(0x0a, 0x0a, 0x0a);
/// neutral-500: oklch(55.6% 0 0).
const NEUTRAL_500: Color32 = Color32::from_rgb(0x73, 0x73, 0x73);
/// The medium shadow: 0 4px 6px -1px rgb(0 0 0 / 0.1), its spread dropped.
const SHADOW_MD: egui::epaint::Shadow =
    egui::epaint::Shadow { offset: [0, 4], blur: 6, spread: 0, color: Color32::from_black_alpha(26) };
/// amber-500: oklch(76.9% 0.188 70.08) as `#f59e0b`.
const AMBER: Color32 = Color32::from_rgb(0xf5, 0x9e, 0x0b);
/// The large shadow: 0 10px 15px -3px rgb(0 0 0 / 0.1), its spread dropped (egui's spread grows only).
const SHADOW_LG: egui::epaint::Shadow =
    egui::epaint::Shadow { offset: [0, 10], blur: 15, spread: 0, color: Color32::from_black_alpha(26) };

/// `oklch(1 0 0 / alpha)` for the dark theme's translucent borders.
const fn white_alpha(a: u8) -> Color32 {
    Color32::from_rgba_premultiplied(a, a, a, a)
}

impl Tokens {
    /// `:root`.
    pub const LIGHT: Self = Self {
        dark: false,
        // oklch(1 0 0)
        background: Color32::from_rgb(0xff, 0xff, 0xff),
        // oklch(0.145 0 0)
        foreground: Color32::from_rgb(0x0a, 0x0a, 0x0a),
        // oklch(1 0 0)
        card: Color32::from_rgb(0xff, 0xff, 0xff),
        // oklch(0.145 0 0)
        card_foreground: Color32::from_rgb(0x0a, 0x0a, 0x0a),
        // oklch(1 0 0)
        popover: Color32::from_rgb(0xff, 0xff, 0xff),
        // oklch(0.145 0 0)
        popover_foreground: Color32::from_rgb(0x0a, 0x0a, 0x0a),
        // oklch(0.488 0.243 264.376)
        primary: Color32::from_rgb(0x14, 0x47, 0xe6),
        // oklch(0.97 0.014 254.604)
        primary_foreground: Color32::from_rgb(0xef, 0xf6, 0xff),
        // oklch(0.967 0.001 286.375)
        secondary: Color32::from_rgb(0xf4, 0xf4, 0xf5),
        // oklch(0.21 0.006 285.885)
        secondary_foreground: Color32::from_rgb(0x18, 0x18, 0x1b),
        // oklch(0.97 0 0)
        muted: Color32::from_rgb(0xf5, 0xf5, 0xf5),
        // oklch(0.556 0 0)
        muted_foreground: Color32::from_rgb(0x73, 0x73, 0x73),
        // oklch(0.97 0 0)
        accent: Color32::from_rgb(0xf5, 0xf5, 0xf5),
        // oklch(0.205 0 0)
        accent_foreground: Color32::from_rgb(0x17, 0x17, 0x17),
        // oklch(0.577 0.245 27.325), clipped
        destructive: Color32::from_rgb(0xe7, 0x00, 0x0b),
        destructive_foreground: Color32::WHITE,
        // oklch(0.553 0.195 38.402), clipped
        warning: Color32::from_rgb(0xca, 0x35, 0x00),
        // oklch(0.98 0.016 73.684), clipped
        warning_foreground: Color32::from_rgb(0xff, 0xf7, 0xed),
        // green-700, blue-600
        success: Color32::from_rgb(0x00, 0x82, 0x36),
        info: Color32::from_rgb(0x15, 0x5d, 0xfc),
        // oklch(0.922 0 0)
        border: Color32::from_rgb(0xe5, 0xe5, 0xe5),
        // oklch(0.922 0 0)
        input: Color32::from_rgb(0xe5, 0xe5, 0xe5),
        // oklch(0.708 0 0)
        ring: Color32::from_rgb(0xa1, 0xa1, 0xa1),
        // oklch(0.985 0 0)
        sidebar: Color32::from_rgb(0xfa, 0xfa, 0xfa),
        // oklch(0.145 0 0)
        sidebar_foreground: Color32::from_rgb(0x0a, 0x0a, 0x0a),
        // oklch(0.922 0 0)
        sidebar_border: Color32::from_rgb(0xe5, 0xe5, 0xe5),
        // oklch(0.546 0.245 262.881)
        sidebar_primary: Color32::from_rgb(0x15, 0x5d, 0xfc),
        // oklch(0.97 0.014 254.604)
        sidebar_primary_foreground: Color32::from_rgb(0xef, 0xf6, 0xff),
        // oklch(0.97 0 0)
        sidebar_accent: Color32::from_rgb(0xf5, 0xf5, 0xf5),
        // oklch(0.205 0 0)
        sidebar_accent_foreground: Color32::from_rgb(0x17, 0x17, 0x17),
        // oklch(0.708 0 0)
        sidebar_ring: Color32::from_rgb(0xa1, 0xa1, 0xa1),
        // red-600: oklch(57.7% 0.245 27.325), clipped
        axis_x: Color32::from_rgb(0xe7, 0x00, 0x0b),
        // emerald-600: oklch(59.6% 0.145 163.225), clipped
        axis_y: Color32::from_rgb(0x00, 0x99, 0x66),
        // blue-600: oklch(54.6% 0.245 262.881)
        axis_z: Color32::from_rgb(0x15, 0x5d, 0xfc),
        anchor: Color32::from_rgb(0xf9, 0x73, 0x16),
        // blue-500: oklch(62.3% 0.214 259.815)
        height_below: Color32::from_rgb(0x2b, 0x7f, 0xff),
        // amber-500: oklch(76.9% 0.188 70.08)
        height_above: Color32::from_rgb(0xfe, 0x9a, 0x00),
        marker_target: Color32::from_rgb(0x3d, 0x44, 0x4d),
        marker_anchor: Color32::from_rgb(0xf5, 0x8b, 0x24),
        marker_rim: Color32::from_rgb(0xff, 0xff, 0xff),
        tool_shaft: Color32::from_rgb(0xaa, 0xb1, 0xb9),
        camera_background: NEUTRAL_950,
        camera_status: NEUTRAL_500,
        shadow_md: SHADOW_MD,
        shadow_lg: SHADOW_LG,
        amber: AMBER,
        radius: RADII,
    };

    /// `.dark`.
    pub const DARK: Self = Self {
        dark: true,
        // oklch(0.145 0 0)
        background: Color32::from_rgb(0x0a, 0x0a, 0x0a),
        // oklch(0.985 0 0)
        foreground: Color32::from_rgb(0xfa, 0xfa, 0xfa),
        // oklch(0.205 0 0)
        card: Color32::from_rgb(0x17, 0x17, 0x17),
        // oklch(0.985 0 0)
        card_foreground: Color32::from_rgb(0xfa, 0xfa, 0xfa),
        // oklch(0.205 0 0)
        popover: Color32::from_rgb(0x17, 0x17, 0x17),
        // oklch(0.985 0 0)
        popover_foreground: Color32::from_rgb(0xfa, 0xfa, 0xfa),
        // oklch(0.424 0.199 265.638)
        primary: Color32::from_rgb(0x19, 0x3c, 0xb8),
        // oklch(0.97 0.014 254.604)
        primary_foreground: Color32::from_rgb(0xef, 0xf6, 0xff),
        // oklch(0.274 0.006 286.033)
        secondary: Color32::from_rgb(0x27, 0x27, 0x2a),
        // oklch(0.985 0 0)
        secondary_foreground: Color32::from_rgb(0xfa, 0xfa, 0xfa),
        // oklch(0.269 0 0)
        muted: Color32::from_rgb(0x26, 0x26, 0x26),
        // oklch(0.708 0 0)
        muted_foreground: Color32::from_rgb(0xa1, 0xa1, 0xa1),
        // oklch(0.269 0 0)
        accent: Color32::from_rgb(0x26, 0x26, 0x26),
        // oklch(0.985 0 0)
        accent_foreground: Color32::from_rgb(0xfa, 0xfa, 0xfa),
        // oklch(0.704 0.191 22.216), clipped
        destructive: Color32::from_rgb(0xff, 0x64, 0x67),
        destructive_foreground: Color32::WHITE,
        // oklch(0.646 0.222 41.116), clipped
        warning: Color32::from_rgb(0xf5, 0x49, 0x00),
        // oklch(0.98 0.016 73.684), clipped
        warning_foreground: Color32::from_rgb(0xff, 0xf7, 0xed),
        // green-400, blue-400
        success: Color32::from_rgb(0x05, 0xdf, 0x72),
        info: Color32::from_rgb(0x51, 0xa2, 0xff),
        // oklch(1 0 0 / 10%)
        border: white_alpha(26),
        // oklch(1 0 0 / 15%)
        input: white_alpha(38),
        // oklch(0.556 0 0)
        ring: Color32::from_rgb(0x73, 0x73, 0x73),
        // oklch(0.205 0 0)
        sidebar: Color32::from_rgb(0x17, 0x17, 0x17),
        // oklch(0.985 0 0)
        sidebar_foreground: Color32::from_rgb(0xfa, 0xfa, 0xfa),
        // oklch(1 0 0 / 10%)
        sidebar_border: white_alpha(26),
        // oklch(0.623 0.214 259.815), clipped
        sidebar_primary: Color32::from_rgb(0x2b, 0x7f, 0xff),
        // oklch(0.97 0.014 254.604)
        sidebar_primary_foreground: Color32::from_rgb(0xef, 0xf6, 0xff),
        // oklch(0.269 0 0)
        sidebar_accent: Color32::from_rgb(0x26, 0x26, 0x26),
        // oklch(0.985 0 0)
        sidebar_accent_foreground: Color32::from_rgb(0xfa, 0xfa, 0xfa),
        // oklch(0.556 0 0)
        sidebar_ring: Color32::from_rgb(0x73, 0x73, 0x73),
        // red-400: oklch(70.4% 0.191 22.216), clipped
        axis_x: Color32::from_rgb(0xff, 0x64, 0x67),
        // emerald-400: oklch(76.5% 0.177 163.223), clipped
        axis_y: Color32::from_rgb(0x00, 0xd4, 0x92),
        // blue-400: oklch(70.7% 0.165 254.624), clipped
        axis_z: Color32::from_rgb(0x51, 0xa2, 0xff),
        anchor: Color32::from_rgb(0xf9, 0x73, 0x16),
        // blue-500: oklch(62.3% 0.214 259.815)
        height_below: Color32::from_rgb(0x2b, 0x7f, 0xff),
        // amber-500: oklch(76.9% 0.188 70.08)
        height_above: Color32::from_rgb(0xfe, 0x9a, 0x00),
        marker_target: Color32::from_rgb(0x3d, 0x44, 0x4d),
        marker_anchor: Color32::from_rgb(0xf5, 0x8b, 0x24),
        marker_rim: Color32::from_rgb(0xff, 0xff, 0xff),
        tool_shaft: Color32::from_rgb(0xaa, 0xb1, 0xb9),
        camera_background: NEUTRAL_950,
        camera_status: NEUTRAL_500,
        shadow_md: SHADOW_MD,
        shadow_lg: SHADOW_LG,
        amber: AMBER,
        radius: RADII,
    };

    /// `axis`'s colour in the UI (its labels and jog buttons).
    pub fn axis(&self, axis: openspindle_ports::Axis) -> Color32 {
        match axis {
            openspindle_ports::Axis::X => self.axis_x,
            openspindle_ports::Axis::Y => self.axis_y,
            openspindle_ports::Axis::Z => self.axis_z,
        }
    }

    /// A height map cell's tint: below or above zero, `level` 0–4 from the smallest step to the
    /// largest (blue-500 at 5 % … 50 %, amber above).
    pub fn height_tint(&self, below: bool, level: u8) -> Color32 {
        const ALPHA: [f32; 5] = [0.05, 0.15, 0.25, 0.35, 0.5];
        let base = match below {
            true => self.height_below,
            false => self.height_above,
        };
        base.gamma_multiply(ALPHA[usize::from(level).min(ALPHA.len() - 1)])
    }

    /// A severity's colour: errors destructive, warnings the warning tone, information the info
    /// tone, success the success tone. Every level → colour choice is this one.
    pub fn severity(&self, severity: openspindle_present::Severity) -> Color32 {
        match severity {
            openspindle_present::Severity::Error => self.destructive,
            openspindle_present::Severity::Warning => self.warning,
            openspindle_present::Severity::Info => self.info,
            openspindle_present::Severity::Success => self.success,
        }
    }

    /// The ring around cards, popovers and floating cards.
    pub fn ring(&self) -> Color32 {
        self.foreground.gamma_multiply(super::metrics::opacity::RING)
    }

    /// A field's fill (the input colour at 20 %, 30 % in the dark theme), opaque over the background.
    pub fn field_fill(&self) -> Color32 {
        match self.dark {
            true => over(self.background, self.input, 0.3),
            false => over(self.background, self.input, 0.2),
        }
    }

    /// A field's fill as a wash over what is behind it (the input colour at 20 %, 30 % in the dark theme), for a
    /// control on a card or a popover rather than on the background.
    pub fn input_wash(&self) -> Color32 {
        match self.dark {
            true => self.input.gamma_multiply(0.3),
            false => self.input.gamma_multiply(0.2),
        }
    }

    /// A hovered row, tile or item.
    pub fn row_hover(&self) -> Color32 {
        self.muted
    }

    /// A chosen row, tile or item: the muted colour at half strength.
    pub fn row_selected(&self) -> Color32 {
        self.muted.gamma_multiply(super::metrics::opacity::HALF)
    }

    /// A highlighted menu or select row (the foreground at 10 %).
    pub fn menu_highlight(&self) -> Color32 {
        self.foreground.gamma_multiply(0.1)
    }

    /// A ghost control's hover (muted, at half strength in the dark theme), and a pressed toolbar
    /// button's fill in the light theme.
    pub fn ghost_hover(&self) -> Color32 {
        match self.dark {
            true => self.muted.gamma_multiply(super::metrics::opacity::HALF),
            false => self.muted,
        }
    }

    /// A secondary control's hover (the secondary colour plus 5 % foreground).
    pub fn secondary_hover(&self) -> Color32 {
        over(self.secondary, self.foreground, 0.05)
    }

    /// `colour` as a tinted fill (10 %, 20 % in the dark theme).
    pub fn tint(&self, colour: Color32) -> Color32 {
        match self.dark {
            true => colour.gamma_multiply(0.2),
            false => colour.gamma_multiply(0.1),
        }
    }

    pub fn of(theme: egui::Theme) -> Self {
        match theme {
            egui::Theme::Light => Self::LIGHT,
            egui::Theme::Dark => Self::DARK,
        }
    }
}

/// `top` at `opacity` (0–1) over the opaque `base`, as a translucent fill composites (in sRGB).
pub fn over(base: Color32, top: Color32, opacity: f32) -> Color32 {
    base.blend(top.gamma_multiply(opacity))
}

/// A colour the view models carry (a stock's, a fixture's swatch) as egui's colour.
pub fn rgb(colour: openspindle_ports::Rgb) -> Color32 {
    let [r, g, b] = colour.0;
    Color32::from_rgb(r, g, b)
}
