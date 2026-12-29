//! A device's anchors as its machine stores them, in machine X and Y.

use openspindle_machine_contract::anchors::AnchorPosition;
use openspindle_machine_contract::primitives::is_coordinate;

/// Whether X and Y are within machine coordinates' bounds.
pub fn is_anchor_xy(value: [f64; 2]) -> bool {
    value.iter().all(|coordinate| is_coordinate(*coordinate))
}

/// A device's anchors (machine X and Y) with one moved to `position`, as a probing found it.
/// The others stay where they are, unless the first moves and they follow it (`follow`): the Z1
/// stores Anchor 2 as its offset from Anchor 1, so its own configuration has it move along.
pub fn with_moved_anchor(
    anchors: &[AnchorPosition],
    anchor_id: &str,
    position: [f64; 2],
    follow: bool,
) -> Vec<AnchorPosition> {
    let Some(moved) = anchors.iter().find(|anchor| anchor.id == anchor_id) else {
        return anchors.to_vec();
    };
    let (dx, dy) = (position[0] - moved.x, position[1] - moved.y);
    let first = anchors.first().is_some_and(|anchor| anchor.id == anchor_id);
    anchors
        .iter()
        .map(|anchor| {
            if anchor.id == anchor_id {
                AnchorPosition { id: anchor.id.clone(), x: position[0], y: position[1] }
            } else if first && follow {
                AnchorPosition { id: anchor.id.clone(), x: anchor.x + dx, y: anchor.y + dy }
            } else {
                anchor.clone()
            }
        })
        .collect()
}
