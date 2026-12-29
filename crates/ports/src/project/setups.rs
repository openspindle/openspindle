//! Setups: the domain's setup (`setups.add`), section groups (`groups.set`) and a setup's notices.

use serde::{Deserialize, Serialize};

use crate::Millis;

/// A whole setup as the domain keeps it, for adding one: an import's, Probe anchor's.
pub use openspindle_domain::setup::setup::Setup;

/// A named selection of program sections, by their stable ids (the domain's `Group`, the same
/// JSON).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Group {
    pub id: String,
    pub name: String,
    pub section_ids: Vec<String>,
}

/// Something the setup tells its user (a fixture it left out, a stale setup), until dismissed.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetupNoticeOutline {
    pub id: String,
    pub message: String,
    pub created_at: Millis,
}
