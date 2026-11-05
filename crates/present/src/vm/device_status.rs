//! The Device Status card's view model (P07).

use super::{LoadingVm, ReadingVm};

/// The live status card: the readings the machine reports, in order. A reading not reported is
/// not shown.
#[derive(Clone, Debug, PartialEq)]
pub struct DeviceStatusVm {
    /// "State", "Feed Rate", "Tool Length Offset", "Spindle Temperature", "Controller Temperature".
    pub readings: Vec<ReadingVm>,
    /// While a connected machine has not reported its status yet.
    pub loading: Option<LoadingVm>,
}

impl DeviceStatusVm {
    /// Whether the card has anything to show.
    pub fn is_empty(&self) -> bool {
        self.readings.is_empty() && self.loading.is_none()
    }
}
