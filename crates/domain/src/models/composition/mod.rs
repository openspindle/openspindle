//! The composition (composition audit §3): everything on the machine is a model or a point of
//! one, in one tree. A model is a tree of nodes, each with its own frame, Origin, mesh, joint
//! and named points (`Node`); the library holds models by id (`Model`), tagged with what they
//! are for (`Category`). A setup is occurrences of models (`Occurrence`) under the occurrence of a machine model, each
//! placed by an assembly relation to the others' points (`Relation`, `Constraint`), its model's joints
//! where it has them (`JointState`). One resolver (`resolve`) composes them all into frames in
//! the machine's coordinates (`Resolved`), reporting what it cannot (`Problem`).

mod frame_file;

pub mod assembly;
pub mod category;
pub mod joint;
pub mod model;
pub mod model_edit;
pub mod node;
pub mod path;
pub mod point;
pub mod problem;
pub mod query;
pub mod relation;
pub mod resolve;
pub mod use_;

pub use crate::models::geometry::Entity;
pub use assembly::Assembly;
pub use category::Category;
pub use joint::{JointMotion, JointState};
pub use model::{Model, ModelSource};
pub use model_edit::{Limit, ModelEdit};
pub use node::{MeshSource, Node};
pub use path::{NodeId, NodePath, NodeRef};
pub use point::{Alias, GeometryRef, OwnRef, Point};
pub use problem::Problem;
pub use query::{DegreesOfFreedom, NodePoint, Resolved, ResolvedNode, ResolvedPoint, Solid};
pub use relation::{Constraint, ConstraintKind, Datum, Relation};
pub use resolve::resolve;
pub use use_::{Occurrence, OccurrencePoint, OccurrenceSource, PositionBasis};
