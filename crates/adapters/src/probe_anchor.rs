//! Probe anchor and Save as anchor's position.
//!
//! - [`outline`]: the domain's setup "Probe anchor" on the project's device
//!   (`probe_anchor_setup`) as a record, or why there is none.
//! - [`found`]: where a finished 3D probing found its corner or centre, from the contacts the
//!   machine reported, to keep as an anchor (`found_anchor`).

use openspindle_domain::anchors::positions::with_moved_anchor;
use openspindle_domain::anchors::probe_anchor::probe_anchor_setup;
use openspindle_domain::probing::tasks::origin::result::found_anchor;
use openspindle_domain::workspace::workspace::WorkspaceState;
use openspindle_machine_contract::anchors as contract;
use openspindle_ports::{AnchorPosition, JobMeasurement, ProbeAnchorOutline, SetupId};

pub(crate) fn outline(state: &WorkspaceState) -> ProbeAnchorOutline {
    match probe_anchor_setup(state) {
        Ok(plate) => ProbeAnchorOutline { setup: Some(plate), reason: None },
        Err(reason) => ProbeAnchorOutline { setup: None, reason: Some(reason) },
    }
}

/// Where a 3D probing of `setup` found its corner or centre, machine X and Y
/// (`found_anchor`).
pub(crate) fn found(
    state: &WorkspaceState,
    plate: &SetupId,
    measurement: &JobMeasurement,
) -> Option<[f64; 2]> {
    let JobMeasurement::Contacts { contacts, .. } = measurement else {
        return None;
    };
    found_anchor(state, &plate.0, contacts)
}

/// The device's anchors with `anchor` moved to `position`, the others as its firmware keeps them
/// (`with_moved_anchor`).
pub(crate) fn moved(
    anchors: &[AnchorPosition],
    anchor: &str,
    position: [f64; 2],
    follow: bool,
) -> Vec<AnchorPosition> {
    let anchors: Vec<contract::AnchorPosition> = anchors
        .iter()
        .map(|anchor| contract::AnchorPosition { id: anchor.id.clone(), x: anchor.x, y: anchor.y })
        .collect();
    with_moved_anchor(&anchors, anchor, position, follow)
        .into_iter()
        .map(|anchor| AnchorPosition { id: anchor.id, x: anchor.x, y: anchor.y })
        .collect()
}
