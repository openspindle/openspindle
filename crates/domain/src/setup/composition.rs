//! A setup's assembly is a composition (composition audit §3): the occurrence of its machine's model at the
//! root, with its anchors and its tool setter as read; the occurrences of the models on it (a board, a
//! vise, clamps), its stock (a box the tool may cut), its work origin and its part, each placed by
//! a relation to another's point; and the models they are of. `resolve` places them all in the
//! machine's coordinates, and what reads where something is on a setup reads that, in the
//! table's coordinates (`Resolved::frame_in` and the rest, of `Setup::table`).
//!
//! A setup's occurrences are of the machine definitions' accessories, read live, and of the models the project keeps
//! (`WorkspaceState::used_models`, the Models library's as the project has them), which the
//! setup holds while it is in a workspace (`Setup::models`); its part's model is the project's
//! part.

use std::sync::Arc;

use super::setup::Setup;
use crate::geometry::rotation::Frame3;
use crate::machines::catalog::definition_of_assembly;
use crate::machines::definition::MachineDefinition;
use crate::models::composition::{
    Assembly, Model, ModelSource, NodeId, NodeRef, OccurrenceSource, Problem, Resolved, resolve,
};
use crate::models::library::definition_models;
use crate::models::model::BoundingBox;
use crate::primitives::Point3;

/// The root of the occurrence `id`.
pub fn occurrence_node(id: &str) -> NodeRef {
    NodeRef::root(&NodeId::new(id))
}

/// The models a setup's occurrences are of besides the machine definitions': those the project keeps that it uses, and
/// its part's. Two are the same when they hold the same models.
#[derive(Debug, Clone, Default)]
pub struct SetupModels(pub Arc<Vec<Model>>);

impl PartialEq for SetupModels {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0) || self.0 == other.0
    }
}

impl SetupModels {
    /// The models `setup` uses of `used` (the project's).
    pub fn of(setup: &Assembly, used: &[Model]) -> Self {
        let ids: Vec<&str> = setup
            .occurrences()
            .into_iter()
            .filter_map(|member| match &member.model {
                OccurrenceSource::Model { id } => Some(id.as_str()),
                _ => None,
            })
            .collect();
        Self(Arc::new(used.iter().filter(|model| ids.contains(&model.id.as_str())).cloned().collect()))
    }
}

/// The models a setup's occurrences are of: some of the project's (`models`), then the machine definitions'.
#[derive(Debug, Clone, Copy)]
pub struct AssemblyModels<'a>(pub &'a [Model]);

impl ModelSource for AssemblyModels<'_> {
    fn model(&self, id: &str) -> Option<&Model> {
        self.0.iter().chain(definition_models()).find(|model| model.id == id)
    }
}

impl Setup {
    /// Where the models its occurrences are of are found (`Setup::models`).
    pub fn source(&self) -> AssemblyModels<'_> {
        AssemblyModels(&self.models.0)
    }

    /// Everything of its setup placed, in the machine's coordinates (`composition::resolve`).
    pub fn resolved(&self) -> Resolved {
        resolve(&self.assembly, &self.source())
    }

    /// Its machine's table, whose frame is the table's coordinates; a missing model on a machine
    /// no machine definition has.
    pub fn table(&self) -> Result<NodeRef, Problem> {
        table_of(&self.assembly, &self.source())
    }

    /// Its work origin on its table.
    pub fn work_origin(&self) -> Result<Point3, Problem> {
        work_origin(&self.resolved(), &self.table()?)
    }

    /// Its stock's box on its table, along the table's axes; None without stock, or where its
    /// composition does not place it.
    pub fn stock_box(&self) -> Option<BoundingBox> {
        let resolved = self.resolved();
        resolved.bounds_in(&resolved.stock().ok()?, &self.table().ok()?).ok()
    }
}

/// A setup's machine's table, whose frame is the table's coordinates; a missing model on a
/// machine no machine definition has.
pub fn table_of(setup: &Assembly, models: &dyn ModelSource) -> Result<NodeRef, Problem> {
    definition_of_assembly(setup, models).map(MachineDefinition::table).ok_or_else(|| unknown_machine(setup))
}

/// The work origin of a resolved setup, in the coordinates of `of` (its table).
pub fn work_origin(resolved: &Resolved, of: &NodeRef) -> Result<Point3, Problem> {
    Ok(resolved.frame_in(&resolved.wcs()?, of)?.origin)
}

/// What a setup on a machine no machine definition has cannot place: its machine's model.
pub fn unknown_machine(setup: &Assembly) -> Problem {
    let model = match &setup.machine.model {
        OccurrenceSource::Model { id } => id.clone(),
        OccurrenceSource::FixedBox { .. }
        | OccurrenceSource::RelativeBox { .. }
        | OccurrenceSource::CoordinateSystem => String::new(),
    };
    Problem::MissingModel { use_id: setup.machine.id.clone(), model }
}

/// Whether two frames are the same to the nanometre.
pub fn same_frame(a: &Frame3, b: &Frame3) -> bool {
    let near = |a: Point3, b: Point3, by: f64| (0..3).all(|axis| (a[axis] - b[axis]).abs() <= by);
    near(a.origin, b.origin, 1e-6) && near(a.x, b.x, 1e-9) && near(a.y, b.y, 1e-9) && near(a.z, b.z, 1e-9)
}
