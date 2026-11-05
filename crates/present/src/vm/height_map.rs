//! The height map's view models (P10): the Device row and the Height Map dialog.

use std::sync::Arc;

use super::{ActionVm, EmptyVm, HeaderVm, ReadingVm};

/// The Device page's Height map card.
#[derive(Clone, Debug, PartialEq)]
pub struct HeightMapVm {
    /// "Height Map", its "Open" at its end (opens the dialog, then reads the map when the
    /// machine applies one it can be read from now, so the dialog shows the map it cuts along
    /// rather than the one read last), and under it "5 × 4 points · 18:14:49 UTC" once the
    /// device has a stored map.
    pub header: HeaderVm,
}

/// The Height Map dialog.
#[derive(Clone, Debug, PartialEq)]
pub struct HeightMapDialogVm {
    pub title: &'static str,
    /// Names the dialog's own state (its tab) per device, as the `key` does.
    pub key: String,
    pub clear: ActionVm,
    pub retrieve: ActionVm,
    /// Whether the machine applies a map now, while its status reports it.
    pub compensation: Option<ReadingVm>,
    /// Why the latest Retrieve failed.
    pub error: Option<String>,
    /// The stored map, or what shows without one.
    pub map: Result<Arc<HeightMapGridVm>, EmptyVm>,
    pub close: ActionVm,
}

/// A map's facts (`HeightMapFacts`) and its colour-coded grid.
#[derive(Clone, Debug, PartialEq)]
pub struct HeightMapGridVm {
    pub grid: ReadingVm,
    pub minimum: ReadingVm,
    pub maximum: ReadingVm,
    pub range: ReadingVm,
    pub heights: HeightGridVm,
}

/// A height map's colour-coded heights (`HeightMapGrid`), in the dialog, the review and, compact,
/// a stage card.
#[derive(Clone, Debug, PartialEq)]
pub struct HeightGridVm {
    /// For a card: narrower cells, axis labels to a tenth and heights to hundredths, and no
    /// captions over the grid (`compact`).
    pub compact: bool,
    /// Over the grid, unless compact: "Relative height · mm", and what the axis labels are
    /// (offsets from the grid start, or indices).
    pub caption: &'static str,
    pub axes: &'static str,
    /// "Y / X" or "Row / Col".
    pub corner: &'static str,
    pub columns: Vec<String>,
    /// In the device's reported order.
    pub rows: Vec<HeightRowVm>,
    /// "Blue − · Orange +", with " · Red: outlier" when it marks outliers.
    pub legend: String,
    /// "20 / 20 measured".
    pub measured: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct HeightRowVm {
    pub label: String,
    pub cells: Vec<HeightCellVm>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct HeightCellVm {
    /// "+0.1047" ("+0.10" compact), or blank unmeasured.
    pub text: String,
    /// "X 10 · Y 20 mm: +0.0880 mm", with " · Outlier" for an outlier.
    pub tooltip: String,
    pub tint: HeightTint,
    /// Shown as a destructive badge.
    pub outlier: bool,
}

/// A cell's colour: unmeasured, or blue below zero and amber above, 0–4 by how far from zero
/// against the map's largest height.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeightTint {
    Unmeasured,
    Below(u8),
    Above(u8),
}
