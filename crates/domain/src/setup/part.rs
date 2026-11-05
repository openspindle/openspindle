//! The part a setup's program machines, as the CAM program that made it modelled it (an Autodesk
//! Fusion setup's model): a model of the project's in its design's coordinates, which the setup's
//! part occurrence places on its work origin by where the program had its work coordinates.

use openspindle_machine_contract::Invalid;
use serde::{Deserialize, Serialize};

use crate::geometry::rotation::Frame3;
use crate::models::composition::Model;
use crate::models::model::ModelRef;
use crate::primitives::check;

/// A part as its CAM program models it: its model, the design (millimetres, Z up, in the design's
/// coordinates, each node drawing a mesh of the project's, `WorkspaceState::models`), and the
/// design's frame in the work coordinates the program had, where the setup's part occurrence places it
/// on the work origin.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgramPart {
    pub model: Model,
    pub at: Frame3,
}

impl ProgramPart {
    /// Its model whole and drawing the project's meshes only (`validate_part`), placed by a frame
    /// that only turns and moves.
    pub fn validate(&self) -> Result<(), Invalid> {
        validate_part(&self.model)?;
        check(self.at.is_rigid(), "The work coordinate system's axes are not square and right-handed.")
    }
}

/// A part's model: whole, and drawing the project's meshes only (`ModelRef::Project`).
pub fn validate_part(model: &Model) -> Result<(), Invalid> {
    model.validate()?;
    check(
        model.root.meshes().iter().all(|mesh| matches!(mesh, ModelRef::Project { .. })),
        "A part's model draws the project's meshes only.",
    )
}

/// Whether two part models are of one design: of one Fusion document where both say theirs,
/// else of one name.
pub fn same_design(a: &Model, b: &Model) -> bool {
    match (&a.fusion_document, &b.fusion_document) {
        (Some(mine), Some(theirs)) => mine == theirs,
        _ => a.name == b.name,
    }
}
