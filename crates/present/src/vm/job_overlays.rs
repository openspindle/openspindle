//! The Job view's overlay view model (P26): the machine's status, as a card over the 3D view's
//! bottom right.

use super::ReadingVm;

/// What is drawn over the Job page's 3D view; nothing while the machine reports no telemetry.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct JobOverlaysVm {
    pub status: Option<MachineStatusVm>,
}

/// The spindle's temperature and speed, the vacuum, the spindle air and the feed rate, each by
/// its icon.
#[derive(Clone, Debug, PartialEq)]
pub struct MachineStatusVm {
    pub temperature: ReadingVm,
    pub speed: ReadingVm,
    pub vacuum: ReadingVm,
    pub air: ReadingVm,
    pub feed: ReadingVm,
}
