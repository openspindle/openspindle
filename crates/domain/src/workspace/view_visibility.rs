//! What a project's 3D views show of each kind of thing, and the nodes and operations they hide; saved with the
//! project.

use serde::{Deserialize, Serialize};

use crate::models::composition::NodeRef;

/// How the 3D views draw a kind of thing they show.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Visibility {
    Show,
    /// Drawn see-through.
    Semi,
    Hide,
}

/// What the 3D views show of each kind of thing, as the user chose it for the project; `None` leaves it to the
/// app (Auto).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ViewVisibility {
    /// The CAM program's model of what is machined.
    pub part: Option<Visibility>,
    pub stock: Option<Visibility>,
    pub fixtures: Option<Visibility>,
    pub toolpaths: Option<Visibility>,
    pub bed: Option<Visibility>,
    /// The reference grid.
    pub grid: Option<Visibility>,
}

/// A node or an operation of one of the project's setups the 3D views hide by its own eye: the
/// setup, by id, and the node or the operation by id.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum HiddenItem {
    Node { setup: String, node: NodeRef },
    Operation { setup: String, operation: String },
}

/// What a project's 3D views show, as the project saves it: of each kind of thing, and the nodes
/// they hide.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProjectView {
    pub visibility: ViewVisibility,
    pub hidden: Vec<HiddenItem>,
}
