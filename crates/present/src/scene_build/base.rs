//! The overlays every scene has: each setup's work origin axes.

use openspindle_ports::Frame3;
use openspindle_scene::{LineStyle, PickId, Segment};

use super::convert::point;
use super::{OverlayInput, WORK_AXIS_LENGTH};

pub(super) fn push(input: &OverlayInput<'_>, lines: &mut Vec<Segment>) {
    let OverlayInput { outline, layout, .. } = *input;
    for placed in layout.iter().take(outline.setups.len()) {
        // Toolpaths are drawn from the work coordinate system, turned as it is.
        triad(&placed.work_frame(), None, lines);
    }
}

/// A frame's axes, `WORK_AXIS_LENGTH` long from its origin along each of its own axes, in the
/// axes' colours, each picked as `pick`.
pub(super) fn triad(frame: &Frame3, pick: Option<PickId>, lines: &mut Vec<Segment>) {
    let [x, y, z] = frame.origin;
    let start = point(x, y, z);
    for (axis, style) in
        frame.columns().into_iter().zip([LineStyle::AxisX, LineStyle::AxisY, LineStyle::AxisZ])
    {
        let [dx, dy, dz] = axis.map(|value| value * WORK_AXIS_LENGTH);
        lines.push(Segment { start, end: point(x + dx, y + dy, z + dz), style, pick });
    }
}
