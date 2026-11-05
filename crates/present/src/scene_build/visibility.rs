//! What the views' Visibility panel makes of each kind of thing in the scene: shown, drawn
//! see-through (Semi) or left out, as the user chose it or, on Auto, as the app does.

use openspindle_ports::{ViewVisibility, Visibility};

use super::nodes::Row;

/// How strongly Semi draws a part, a fixture, a bed, a toolpath or the grid, times its own
/// opacity; the stock's Semi is no stronger than this either (`stock_opacity`).
pub const SEMI_OPACITY: f32 = 0.35;
/// Stock is see-through, as the viewer draws it; around a part on show, as faint as CAM
/// programs draw stock around a model, so that the part shows.
const STOCK_OPACITY: f32 = 0.76;
const STOCK_OPACITY_AROUND_PART: f32 = 0.3;

/// What each kind of thing shows as, Auto resolved.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Visibilities {
    pub part: Visibility,
    pub stock: Visibility,
    pub fixtures: Visibility,
    pub toolpaths: Visibility,
    pub bed: Visibility,
    pub grid: Visibility,
}

impl Visibilities {
    /// The app's own choice (Auto): everything shows (the stock in its see-through look).
    pub const AUTO: Self = Self {
        part: Visibility::Show,
        stock: Visibility::Show,
        fixtures: Visibility::Show,
        toolpaths: Visibility::Show,
        bed: Visibility::Show,
        grid: Visibility::Show,
    };

    /// `chosen`, with the app's choice where it leaves one to the app.
    ///
    /// How a kind combines with the items' own eyes in the setup tree:
    /// - An occurrence (the machine, the stock, the part, a fixture, a model) or an operation's toolpath
    ///   is drawn when its row is not Hide and its own eye does not hide it (Hide always wins);
    ///   the row then sets how strongly it is drawn.
    /// - A setup's Show all / Hide all sets its items' eyes only; the panel's All row sets the
    ///   rows.
    /// - Whatever is hidden is left out of the scene, so it is never picked; Semi and Show are.
    pub fn of(chosen: &ViewVisibility) -> Self {
        let auto = Self::AUTO;
        Self {
            part: chosen.part.unwrap_or(auto.part),
            stock: chosen.stock.unwrap_or(auto.stock),
            fixtures: chosen.fixtures.unwrap_or(auto.fixtures),
            toolpaths: chosen.toolpaths.unwrap_or(auto.toolpaths),
            bed: chosen.bed.unwrap_or(auto.bed),
            grid: chosen.grid.unwrap_or(auto.grid),
        }
    }

    /// What the nodes of a row show as.
    pub(super) fn row(&self, row: Row) -> Visibility {
        match row {
            Row::Bed => self.bed,
            Row::Fixtures => self.fixtures,
            Row::Stock => self.stock,
            Row::Part => self.part,
        }
    }
}

/// How strongly something `visibility` says shows is drawn, times its own opacity.
pub(super) fn strength(visibility: Visibility) -> f32 {
    match visibility {
        Visibility::Show => 1.0,
        Visibility::Semi => SEMI_OPACITY,
        Visibility::Hide => 0.0,
    }
}

/// The stock's opacity: its base, 0.76, or 0.3 around a part that shows (the part's row is not
/// Hide); Semi takes the smaller of the base and `SEMI_OPACITY`.
pub(super) fn stock_opacity(stock: Visibility, around_part: bool) -> f32 {
    let base = match around_part {
        true => STOCK_OPACITY_AROUND_PART,
        false => STOCK_OPACITY,
    };
    match stock {
        Visibility::Semi => base.min(SEMI_OPACITY),
        Visibility::Show | Visibility::Hide => base,
    }
}
