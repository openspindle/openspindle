//! Where a job's work origin is before Run (coordinate-model.md, "Resolving before a run"): the
//! setup's work origin occurrence, where its composition places it and how sure that is, the least sure
//! of what it is placed on. A work origin on the point a probing operation earlier in the job
//! probes is known after it (`resolve_for_run`).

use super::setup::Setup;
use crate::models::composition::{GeometryRef, PositionBasis, Relation};
use crate::operations::operation::{Operation, OperationSource, ProbingSource};
use crate::primitives::Point3;
use crate::probing::tasks::origin::params::probe_datum;

/// A work origin resolved: where it is on the table and how sure, or why it cannot be.
#[derive(Debug, Clone, PartialEq)]
pub enum Resolution {
    Resolved {
        at: Point3,
        certainty: PositionBasis,
        /// Why it is as sure as it is.
        reason: String,
    },
    Missing {
        why: String,
    },
}

impl Resolution {
    pub fn is_missing(&self) -> bool {
        matches!(self, Resolution::Missing { .. })
    }

    pub fn certainty(&self) -> Option<PositionBasis> {
        match self {
            Resolution::Resolved { certainty, .. } => Some(*certainty),
            Resolution::Missing { .. } => None,
        }
    }

    pub fn reason(&self) -> &str {
        match self {
            Resolution::Resolved { reason, .. } => reason,
            Resolution::Missing { why } => why,
        }
    }
}

/// The point the work origin is placed on, at it (no offset); None for one placed otherwise.
fn placed_on(plate: &Setup) -> Option<&GeometryRef> {
    match &plate.assembly.wcs_occurrence()?.relation {
        Some(Relation::Joint { to: on, offset, .. })
            if *offset == crate::geometry::rotation::Frame3::IDENTITY =>
        {
            Some(on)
        }
        _ => None,
    }
}

/// The probing reference of an operation that finds an origin.
fn probed(plate: &Setup, operation: &Operation) -> Option<GeometryRef> {
    let OperationSource::Probing(ProbingSource::Origin(origin)) = &operation.source else { return None };
    probe_datum(&origin.params, plate.assembly.stock.as_ref())
}

/// The work origin, for the operation at `index` of the job (None: as the setup is, before any of
/// it runs). The machine's own work offset is known; one on the point a probing operation before it
/// probes is known after it. Turned axes the machine cannot run make it missing.
pub fn work_origin(plate: &Setup, index: Option<usize>) -> Resolution {
    let resolved = plate.resolved();
    let frame = match plate.table().and_then(|table| resolved.frame_in(&resolved.wcs()?, &table)) {
        Ok(frame) => frame,
        Err(problem) => return Resolution::Missing { why: problem.to_string() },
    };
    if !frame.is_unturned() {
        return Resolution::Missing {
            why: "The work origin's axes are turned on the bed, which the machine cannot run: place it along the table's axes.".to_owned(),
        };
    }
    let at = frame.origin;
    let on = placed_on(plate);
    let certainty = resolved
        .wcs()
        .and_then(|wcs| resolved.node(&wcs).map(|node| node.position_basis))
        .unwrap_or(PositionBasis::Estimated);
    let before =
        index.map_or(&plate.operations[..0], |index| &plate.operations[..index.min(plate.operations.len())]);
    let probing = on.and_then(|on| {
        before.iter().find(|operation| probed(plate, operation).is_some_and(|probed| probed == *on))
    });
    match (certainty, probing) {
        (PositionBasis::Nominal, _) => {
            Resolution::Resolved { at, certainty, reason: "It is placed on known points.".to_owned() }
        }
        (_, Some(probing)) => Resolution::Resolved {
            at,
            certainty: PositionBasis::Nominal,
            reason: format!("Probed by {} before this operation.", probing.name),
        },
        (PositionBasis::Measured { .. }, None) => {
            Resolution::Resolved { at, certainty, reason: "It is placed on measured points.".to_owned() }
        }
        (PositionBasis::Estimated, None) => Resolution::Resolved {
            at,
            certainty,
            reason: "It is only as good as how what it is placed on was put there: probe it or confirm it."
                .to_owned(),
        },
    }
}

/// Whether an operation cuts: anything but a probing operation.
pub fn cuts(operation: &Operation) -> bool {
    !matches!(operation.source, OperationSource::Probing(_))
}

/// The work origin of each operation of a job, in its order, as Run will have it (`work_origin`):
/// its position and certainty, or why it is missing.
pub fn resolve_for_run(plate: &Setup) -> Vec<(String, Resolution)> {
    plate
        .operations
        .iter()
        .enumerate()
        .map(|(index, operation)| (operation.id.clone(), work_origin(plate, Some(index))))
        .collect()
}
