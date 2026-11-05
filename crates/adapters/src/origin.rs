//! Where a setup's work origin is in its machine's coordinates
//! (`work_origin_on_machine`), for the outline's `SetupOutline::origin_machine`.

use openspindle_domain::setup::setup::Setup;
use openspindle_domain::setup::work_origin::work_origin_on_machine;

/// A setup's work origin on its machine, X and Y, mm.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct WorkOffset {
    pub position: [f64; 2],
    /// From the machine definition's factory anchor positions rather than ones read from the device.
    pub factory: bool,
}

/// Where `setup`'s work origin is on its machine; None for a setup on the machine's own origin,
/// and one whose anchors were not read from its device.
pub(crate) fn work_offset(plate: &Setup) -> Option<WorkOffset> {
    let origin = work_origin_on_machine(plate)?;
    Some(WorkOffset { position: origin.position, factory: origin.factory })
}
