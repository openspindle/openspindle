//! A setup's assembly: the `setup.setup` patch, the machine profiles, and the setup's read side
//! (origin, anchors, assists, the points and edges arranging snaps to). Table coordinates, mm.

use serde::{Deserialize, Serialize};

pub use openspindle_domain::workspace::machine_program::TableOnMachine;

use crate::machine::SetupAssists;

/// The machine profiles as the domain keeps them: each machine's model and when its anchors were
/// read, and the one selected. The engine (`host::ProfilesEngine`) edits and reads them; storage
/// keeps them.
pub use openspindle_domain::machines::profile::Profiles;

/// A model the user gave for the setup's part: its name and a STEP file, which the adapter reads
/// and measures as the Models library does.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PartModel {
    pub name: String,
    pub step: std::sync::Arc<[u8]>,
}

impl std::fmt::Debug for PartModel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PartModel").field("name", &self.name).field("step", &self.step.len()).finish()
    }
}

/// What `setup.setup` changes (the domain's `SetupPatch`, the same JSON): its assists. Where
/// its occurrences are changes through `Edit::Occurrence`, and its stock through `Edit::SetupStock`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetupPatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assists: Option<SetupAssists>,
}

/// One of a setup's stored anchors: the machine's own, or one its user added.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AnchorOutline {
    pub id: String,
    pub name: String,
    /// Where it is in table coordinates, where the views mark it.
    pub table_position: [f64; 3],
    /// Where the machine stores it.
    pub machine_position: [f64; 2],
    /// One its user added to the machine model rather than one of the device's own.
    pub added: bool,
}

/// A setup's assembly as the presentation reads it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AssemblyOutline {
    /// The work origin's X and Y in the machine's coordinates, as its machine definition places the setup;
    /// None when the machine definition cannot.
    pub origin_machine: Option<[f64; 2]>,
    /// `origin_machine` comes from the machine definition's factory anchor positions, not ones read from the
    /// device.
    pub origin_factory: bool,
    /// The setup's work origin in machine coordinates as the machine definition's firmware places it (the
    /// inverse of its bed position); None without firmware, or without the setup's reading of its
    /// device's tool setter. The Job view's origin card shows
    /// the machine's work offset against it.
    #[serde(default)]
    pub firmware_origin: Option<[f64; 3]>,
    pub assists: SetupAssists,
    /// The machine (device) the setup is set up for.
    pub device_id: Option<String>,
    /// The model of its machine: its machine definition's, or the user's own copy that its machine's anchor reads
    /// edit; None for a machine occurrence of no model.
    pub machine_model: Option<String>,
    /// Where the setup's machine has its table, in machine coordinates (the domain's
    /// `table_on_machine`): Some once the setup's anchors are read from its machine, its Z known
    /// once its tool setter is. Table coordinates are the table's, so a machine position is on the
    /// bed at `from_machine` of it, whatever the work offset is.
    #[serde(default)]
    pub machine_table: Option<TableOnMachine>,
    pub anchors: Vec<AnchorOutline>,
    /// The setup as the assembly places it: the machine's node, its model's nodes and the
    /// occurrences grouped under it, in table coordinates. None for an outline not made from a
    /// assembly.
    #[serde(default)]
    pub root: Option<super::composition::NodeOutline>,
    /// The occurrences its roles name: its work origin, its stock and its part; None for none.
    #[serde(default)]
    pub wcs: Option<super::composition::NodeId>,
    #[serde(default)]
    pub stock: Option<super::composition::NodeId>,
    #[serde(default)]
    pub part: Option<super::composition::NodeId>,
}
