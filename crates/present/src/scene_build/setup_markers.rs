//! The device's stored anchors as points on each setup's bed, bordered in the anchor orange, and
//! what arranging reads of the memo. The markers a move snaps to, the selection's edges and a
//! drag's outline are drawn by the ui over the view.

use openspindle_mesh::Rgba;
use openspindle_ports::{BoundingBox, SetupId};
use openspindle_scene::{LineStyle, Mark, MarkShape, Shown};

use super::{OverlayInput, SceneMemo};

/// The anchor orange, the colour of `Tokens.marker_anchor` too.
const ANCHOR: Rgba = Rgba::hex(0xf58b24);

/// A point at each anchor of each setup, where it is.
pub(super) fn marks(input: &OverlayInput<'_>, out: &mut Vec<Mark>) {
    for (plate, placed) in input.outline.setups.iter().zip(input.layout) {
        for anchor in &plate.assembly.anchors {
            out.push(Mark {
                centre: placed.table_point(anchor.table_position),
                shape: MarkShape::Point,
                style: LineStyle::Custom(ANCHOR),
                opacity: 1.0,
                shown: Shown::Always,
            });
        }
    }
}

impl SceneMemo {
    /// The extent of `setup`'s cutting moves from its work origin, once its toolpath is ready:
    /// where the design's toolpath corners are.
    pub(crate) fn design_extent(&self, plate: &SetupId) -> Option<BoundingBox> {
        self.paths.get(plate).and_then(|cache| cache.cuts)
    }
}
