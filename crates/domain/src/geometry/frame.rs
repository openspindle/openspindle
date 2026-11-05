//! Positions and the coordinate systems they are in. The machine's own coordinates
//! (G53), the bed's (from the work area's front-left corner, on the bed's top), a setup's work
//! coordinates (from its work origin), and coordinates relative to where the probe starts, which
//! only the operator knows.
//!
//! Positions are plain arrays and the frame is the reader's to keep.

use serde::{Deserialize, Serialize};

/// A coordinate system positions are in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Frame {
    Machine,
    Bed,
    Work,
    Probe,
}

/// X and Y in millimetres.
pub type XY = [f64; 2];

/// X, Y and Z in millimetres.
pub type XYZ = [f64; 3];

/// X and Y without a frame: a displacement or an extent (a grid's size, an anchor offset), or,
/// of whole numbers, a count per axis (a grid's points).
pub type Vec2 = [f64; 2];

/// Takes positions from one frame to another.
pub type Transform = Box<dyn Fn(XY) -> XY + Send + Sync>;

/// A point moved by a displacement, in the same frame.
pub fn plus(point: XY, delta: Vec2) -> XY {
    [point[0] + delta[0], point[1] + delta[1]]
}

/// The frames whose origins are `offset` apart: a position in the first plus it is in the second.
pub fn translation(offset: Vec2) -> Transform {
    Box::new(move |[x, y]| [x + offset[0], y + offset[1]])
}
