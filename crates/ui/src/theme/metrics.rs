//! The layout scale: the app's spacing, control sizes, icon sizes, line heights,
//! strokes, widths, opacities and durations, in points and seconds. Every gap, padding and size a
//! screen uses comes from here, or from the component that owns it (a dialog's padding from the
//! dialog host, a card's from the card); a screen never re-types another component's number.

use egui::Margin;

/// The spacing scale (the step × 4 px), named by its step.
pub mod space {
    /// `0.5`.
    pub const S0_5: f32 = 2.0;
    /// `1`.
    pub const S1: f32 = 4.0;
    /// `1.5`.
    pub const S1_5: f32 = 6.0;
    /// `2`.
    pub const S2: f32 = 8.0;
    /// `2.5`.
    pub const S2_5: f32 = 10.0;
    /// `3`.
    pub const S3: f32 = 12.0;
    /// `4`.
    pub const S4: f32 = 16.0;
    /// `5`.
    pub const S5: f32 = 20.0;
    /// `6`.
    pub const S6: f32 = 24.0;
    /// `8`.
    pub const S8: f32 = 32.0;
}

/// The same padding on every side, as egui's `Margin`.
pub const fn pad(all: f32) -> Margin {
    Margin::same(all as i8)
}

/// One padding at the sides and one above and below, as egui's `Margin`.
pub const fn pad_xy(x: f32, y: f32) -> Margin {
    Margin::symmetric(x as i8, y as i8)
}

/// Each side its own padding, as egui's `Margin`.
pub const fn pad_edges(left: f32, right: f32, top: f32, bottom: f32) -> Margin {
    Margin { left: left as i8, right: right as i8, top: top as i8, bottom: bottom as i8 }
}

/// A control's size (a button's, a toggle's, a tab's): its height, side padding,
/// the padding on an icon's side, its text size and its corner radius.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ControlSize {
    /// 20 pt high, 8 pt at the sides, the smallest text.
    Xs,
    /// 24 pt high, 8 pt at the sides, small text.
    Sm,
    /// 28 pt high, 8 pt at the sides, small text.
    #[default]
    Default,
    /// 32 pt high, 10 pt at the sides, small text.
    Lg,
    /// 48 pt high, 8 pt at the sides, medium text: a pad's button (jog, home), its label in the medium weight.
    Pad,
}

impl ControlSize {
    pub const fn height(self) -> f32 {
        match self {
            Self::Xs => space::S5,
            Self::Sm => space::S6,
            Self::Default => 28.0,
            Self::Lg => space::S8,
            Self::Pad => 48.0,
        }
    }

    /// The padding at each side of its label.
    pub const fn pad(self) -> f32 {
        match self {
            Self::Lg => space::S2_5,
            _ => space::S2,
        }
    }

    /// The padding on an icon's side.
    pub const fn pad_icon(self) -> f32 {
        match self {
            Self::Lg => space::S2,
            _ => space::S1_5,
        }
    }

    /// Its label's size.
    pub const fn text(self) -> f32 {
        match self {
            Self::Xs => super::fonts::size::XXS,
            Self::Pad => super::fonts::size::SM,
            Self::Sm | Self::Default | Self::Lg => super::fonts::size::XS,
        }
    }

    /// A button's icon at this size (10, 12, 14 or 16 pt).
    pub const fn icon(self) -> f32 {
        match self {
            Self::Xs => icon::XS,
            Self::Sm => icon::SM,
            Self::Default => icon::MD,
            Self::Lg | Self::Pad => icon::LG,
        }
    }

    /// The stroke of its icons (bold on the small sizes).
    pub const fn icon_stroke(self) -> f32 {
        match self {
            Self::Xs | Self::Sm => icon::STROKE_BOLD,
            _ => icon::STROKE,
        }
    }
}

/// The height of a control (28 pt): buttons, fields, selects, toggles.
pub const CONTROL_HEIGHT: f32 = ControlSize::Default.height();

/// Icon sizes and the Lucide strokes.
pub mod icon {
    /// 10 pt.
    pub const XS: f32 = 10.0;
    /// 12 pt.
    pub const SM: f32 = 12.0;
    /// 14 pt: icon buttons, selects, menus.
    pub const MD: f32 = 14.0;
    /// 16 pt: card titles, sidebars, toggles.
    pub const LG: f32 = 16.0;
    /// 20 pt.
    pub const XL: f32 = 20.0;
    /// 28 pt: a tile's or a device card's icon, a status spinner.
    pub const TILE: f32 = 28.0;
    /// 32 pt: an empty state's or a tile's media.
    pub const XXL: f32 = 32.0;
    /// Lucide's stroke on its 24-unit grid.
    pub const STROKE: f32 = 2.0;
    /// The bold stroke of the small icons.
    pub const STROKE_BOLD: f32 = 2.5;
    /// Lucide's view box.
    pub const VIEW_BOX: f32 = 24.0;
}

/// Line heights.
pub mod line {
    /// Small text (16 pt line).
    pub const XS: f32 = 16.0;
    /// Small text, relaxed (1.625 × 12).
    pub const XS_RELAXED: f32 = 19.5;
    /// Medium text (20 pt line).
    pub const SM: f32 = 20.0;
    /// A row as tall as a line of text plus its leading: readings, switch rows, status lines.
    pub const ROW: f32 = 20.0;
    /// The two readout sizes (28 pt lines): a readout's value (`size::DRO_LG`, `size::DRO_SM`).
    pub const DRO: f32 = 28.0;
}

/// Stroke widths.
pub mod stroke {
    /// A border, a card's ring.
    pub const BORDER: f32 = 1.0;
    /// A focused field's halo, a chosen tile.
    pub const FOCUS: f32 = 2.0;
}

/// Widths that more than one component uses.
pub mod width {
    /// A menu's least width.
    pub const MENU_MIN: f32 = 128.0;
    /// A dropdown menu.
    pub const MENU: f32 = 224.0;
    /// A popover, and a tooltip's widest.
    pub const POPOVER: f32 = 288.0;
    /// A card over the 3D view.
    pub const CARD: f32 = 384.0;
    /// An empty state's text.
    pub const EMPTY_MAX: f32 = 384.0;
    /// The least width of a number field.
    pub const FIELD_MIN: f32 = 48.0;
    /// A field beside its label in a row.
    pub const FIELD: f32 = 144.0;
    /// A label column in a sidebar row.
    pub const LABEL_COLUMN: f32 = 80.0;
    /// A select in a dialog row.
    pub const SELECT: f32 = 224.0;
    /// A short control at a card's row end: a number, a speed.
    pub const CONTROL_S: f32 = 112.0;
    /// A wider control at a row's end: a select of named sizes or catalogs.
    pub const CONTROL_M: f32 = 176.0;
    /// A sidebar dialog's sidebar (192 pt).
    pub const SIDEBAR: f32 = 192.0;
    /// A toast.
    pub const TOAST: f32 = 356.0;
    /// A hint card over the 3D view.
    pub const HINT: f32 = 448.0;
    /// A page's column at its widest (1024 pt): wider windows leave margins.
    pub const PAGE_MAX: f32 = 1024.0;
    /// The least width of a card standing beside others, or over the 3D view.
    pub const CARD_MIN: f32 = 320.0;
    /// A code listing's line number column.
    pub const LINE_NUMBER: f32 = 48.0;
    /// The approvals card.
    pub const APPROVALS: f32 = 360.0;
    /// The load issues dialog's list at its tallest.
    pub const LOAD_ISSUES_LIST: f32 = 240.0;
    /// The height map grid at its tallest.
    pub const HEIGHT_MAP_GRID: f32 = 440.0;
    /// What a dialog's scrolling body leaves of 85 % of the window for its header and footer.
    pub const BODY_RESERVE: f32 = 80.0;
    /// The Prepare flow bar's height.
    pub const FLOW_BAR_HEIGHT: f32 = 44.0;
}

/// The media box before a title (40 or 48 pt): a media card's picture, a device's.
pub mod media {
    /// 40 pt.
    pub const SM: f32 = 40.0;
    /// 48 pt.
    pub const MD: f32 = 48.0;
}

/// Opacities.
pub mod opacity {
    /// Half: egui fades a disabled `Ui` by this (`Visuals::disabled_alpha`), so
    /// a widget never fades itself again.
    pub const DISABLED: f32 = 0.5;
    /// Text that is there but not in use (a hidden item's name).
    pub const FAINT: f32 = 0.45;
    /// The ring around cards and popovers.
    pub const RING: f32 = 0.1;
    /// A half-strength fill (hover over a row, a muted cell).
    pub const HALF: f32 = 0.5;
}

/// Durations, s.
pub mod duration {
    /// The tooltips show without delay.
    pub const TOOLTIP: f32 = 0.0;
    /// How long the pointer rests on a hinted label before its hint shows.
    pub const HINT: f64 = 0.3;
    /// One turn of a spinner.
    pub const SPIN: f64 = 1.0;
}

/// The 3D view's overlays: how far they sit from the view's edges.
pub const OVERLAY_INSET: f32 = space::S4;
