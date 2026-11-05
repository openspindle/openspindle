//! The anchors' own state: a read or write under way, the machine positions being edited, Save as
//! anchor's choices, and the reads (anchors, tool setter) the setups last followed.

use std::collections::BTreeMap;

use openspindle_ports::{AnchorPosition, SetupId};

#[derive(Clone, Debug, Default)]
pub struct AnchorsView {
    /// Read anchors asked for here is under way.
    pub reading: bool,
    /// Write anchors asked for here is under way.
    pub writing: bool,
    /// While Edit is open: each anchor's machine X and Y, by id, as typed or taken.
    pub editing: Option<BTreeMap<String, [f64; 2]>>,
    pub save: SaveAnchorView,
    /// The device (its machine id) and read the setups last followed, and which setups could
    /// follow it and had then (`followers`): a setup added, imported into or set up again since
    /// follows the same read.
    pub followed: Option<(String, f64, usize)>,
    /// The device and tool setter reading (`read_at`) the setups last followed, and how many
    /// of the project's setups were on the device then: a setup set up on it since follows the
    /// same reading.
    pub tool_setter_followed: Option<(String, f64, usize)>,
    /// Where the last job's 3D probing found its corner or centre (machine X and Y), and its
    /// setup: what Save as anchor keeps.
    pub found: Option<(SetupId, [f64; 2])>,
    /// The job, and how many measurements and contacts `found` was looked for in.
    pub found_in: Option<(String, usize, usize)>,
}

/// Save as anchor's choices, for the dialog they were made in.
#[derive(Clone, Debug, Default)]
pub struct SaveAnchorView {
    /// The dialog they were made in: its setup and the position found. Other dialogs start from
    /// the defaults.
    pub dialog: Option<(SetupId, [f64; 2])>,
    /// The anchor it keeps the position as (`device:<id>`); None for the device's first.
    pub choice: Option<String>,
    /// Whether the device's other anchors move with its first; None for yes.
    pub follow: Option<bool>,
    /// The device's anchors as saving would leave them (`WorkspaceEngine::moved_anchors`),
    /// worked out when the dialog, its choices or the read anchors change; None when the
    /// workspace cannot say.
    pub moved: Option<Vec<AnchorPosition>>,
    /// The read (`fetched_at`) `moved` was worked out from.
    pub moved_from: Option<f64>,
}
