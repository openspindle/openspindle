//! An import under way: its plan and the answers so far; and the library models.

use openspindle_ports::Reason;
use openspindle_ports::host::{ImportAnswer, ImportPlan, ImportTarget, ModelAssetInfo};

#[derive(Clone, Debug, Default)]
pub struct ImportView {
    /// The plan the import wizard asks about, until it is applied or cancelled.
    pub plan: Option<ImportPlan>,
    /// Where the plan's programs go: into setups, or as an operation's update.
    pub target: ImportTarget,
    /// One per question asked so far: the default until the user chooses another.
    pub answers: Vec<ImportAnswer>,
    /// Files that could not be read, said with what the plan leaves out once it is applied.
    pub problems: Vec<String>,
    /// Files are being read or planned (Import…, a drop, a send from Autodesk Fusion).
    pub busy: bool,
    /// Rises with every import started: a plan for an earlier one is dropped.
    pub generation: u64,
    pub error: Option<Reason>,
    /// The model library, once listed.
    pub models: Option<Vec<ModelAssetInfo>>,
}
