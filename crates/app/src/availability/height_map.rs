//! Retrieving the height map: as the machine allows it, one read at a time.

use openspindle_ports::{Availability, AvailabilityKey, MachineReason};

use crate::state::AppState;

/// Whether Retrieve can read the height map now: pending while a read runs, else the snapshot's
/// entry.
pub(super) fn read(state: &AppState) -> Availability {
    match state.height_map.reading.is_some() {
        true => Availability::pending(MachineReason::ReadingHeightMap),
        false => state.machine.snapshot.availability_of(AvailabilityKey::ReadHeightMap),
    }
}
