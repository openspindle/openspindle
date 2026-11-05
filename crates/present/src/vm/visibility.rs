//! The 3D views' Visibility panel: a row a kind of thing they show, each shown, see-through
//! (Transparent) or hidden, as the user picks or, on Auto, as the app chooses; All sets every row.

use super::TableVm;

/// The panel the eye in a view's corner opens.
#[derive(Clone, Debug, PartialEq)]
pub struct VisibilityVm {
    /// The eye's tooltip.
    pub label: &'static str,
    /// A row for each kind of thing the view draws (Part, Stock, Fixture, Toolpath, Bed, Grid),
    /// All first where there are several. Its columns: the kind, then Show, Transparent and Hide
    /// as radios, and Auto (the app chooses) as a checkbox.
    pub table: TableVm,
}
