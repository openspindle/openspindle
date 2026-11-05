//! The panel of a point, wherever it shows: a named point or Origin of a model on its page or of a
//! use in a setup, and a coordinate of a setup's Coordinates. The same fields in the same order
//! for each: its name, what it is, which way it faces, where it is in its model (with Pick), then
//! where it is relative to the setup's WCS and in machine coordinates.

use super::{ActionVm, FieldVm, XyzRowVm};

/// A point's panel. Each field is there where it means something for the point.
#[derive(Clone, Debug, PartialEq)]
pub struct PointPanelVm {
    /// What its controls are kept by.
    pub key: String,
    /// The panel's title: its name.
    pub title: String,
    /// "Name"; it, and the model's own fields after it, are readings for a model that comes with
    /// the app.
    pub name: Option<FieldVm>,
    /// "Feature": Hole, Pin, Slot.
    pub feature: Option<FieldVm>,
    /// "Direction": +X … −Z in its model's axes (a face's normal, a hole's axis).
    pub direction: Option<FieldVm>,
    /// "Position": X, Y and Z in its model's frame, mm.
    pub position: Option<FieldVm>,
    /// Pick, which places it with a click in the view, at Position's end.
    pub pick: Option<ActionVm>,
    /// "WCS" and "Machine", each where known, as read-only X, Y and Z rows.
    pub readings: Vec<XyzRowVm>,
}
