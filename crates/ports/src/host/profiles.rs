//! Machine profiles' rules: what the Machine page reads of them (their outline), the edits they
//! take, and the workspace edits that set setups up from them. The domain logic is the adapter's;
//! the profiles themselves are the domain's (`Profiles`). A profile says when its machine's anchors
//! were read; the anchors go into the user's own machine models its setups are on.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::composition::{Model, NodePath};
use crate::project::{Edit, Profiles, Refusal};

/// An anchor the user added to a machine model, a point of its table: X and Y from the first
/// anchor, mm.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UserAnchor {
    pub id: String,
    pub name: String,
    pub offset: [f64; 2],
}

/// A machine model of the user's own as the Anchors card edits it (`ModelEdit`s on it): where its
/// table and bed are in it, its bed's offset and the anchors its user added.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MachineOutline {
    /// The model's id, in My Models.
    pub model: String,
    /// The names of its machine's own anchors, the first the one the anchors its user added are
    /// kept from.
    pub anchors: Vec<String>,
    /// The node whose points are its anchors.
    pub table: NodePath,
    /// The node boards and fixtures rest on.
    pub bed: NodePath,
    /// Where its machine definition's machine model has the bed in the table, X, Y and Z, mm: the bed offset is
    /// from here.
    pub bed_origin: [f64; 3],
    /// How far its bed sits from where its machine definition's machine model has it, X and Y, mm.
    pub bed_offset: [f64; 2],
    /// The anchors its user added, in order.
    pub added_anchors: Vec<UserAnchor>,
}

/// A machine's profile (or the workspace's, without one).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProfileOutline {
    /// The machine's id (`model:name`), or the workspace profile's.
    pub id: String,
    pub name: String,
    pub device_id: Option<String>,
    /// When its anchors were last read; None before the first read.
    #[serde(default)]
    pub read_anchors_at: Option<crate::Millis>,
}

/// The device profiles as the Device page reads them.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ProfilesOutline {
    pub profiles: Vec<ProfileOutline>,
    /// The profile shown when the project names none: the workspace profile's id.
    pub workspace_profile: String,
    /// The machine models of the user's own in the Models library, of a machine definition.
    pub machines: Vec<MachineOutline>,
}

impl ProfilesOutline {
    pub fn profile(&self, id: &str) -> Option<&ProfileOutline> {
        self.profiles.iter().find(|profile| profile.id == id)
    }
}

/// A change to the machine profiles.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    content = "value",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
#[non_exhaustive]
pub enum ProfileEdit {
    /// A connected machine gets its own profile, made once.
    AdoptDevice { id: String, name: String, model: String },
}

/// A connected machine as a profile names it: its id (`model:name`), its name and its model.
#[derive(Clone, Debug, PartialEq)]
pub struct ProfileDevice {
    pub id: String,
    pub name: String,
    pub model: String,
}

/// The machine profiles' rules. Every call is cheap and runs on the UI thread.
pub trait ProfilesEngine: Send + Sync {
    /// The profiles to use: `stored` where it reads, else new ones with the workspace profile.
    fn loaded(&self, stored: Option<Profiles>) -> Profiles;
    /// What the Machine page reads of the profiles, and of the user's own machine models among
    /// `models` (the Models library's).
    fn outline(&self, profiles: &Profiles, models: &[Model]) -> Result<Arc<ProfilesOutline>, Refusal>;
    fn apply(&self, profiles: &Profiles, edit: &ProfileEdit) -> Result<Profiles, Refusal>;
    /// The anchors read from a connected machine: the profiles with the machine's profile saying
    /// when they were read, and each of `held` (the user's own machine models its setups are on)
    /// of its machine definition with them read into it; None for a machine OpenSpindle has no
    /// machine definition for, or a read that is not valid.
    fn record_anchors(
        &self,
        profiles: &Profiles,
        device: &ProfileDevice,
        configuration: &crate::machine::AnchorConfiguration,
        held: &[Model],
    ) -> Result<Option<(Profiles, Vec<Model>)>, Refusal>;
    /// `setups.machine`: the project's machine becomes the profile's, every setup on it or on none
    /// set up for it, each on the machine model it is on.
    fn use_profile(&self, profiles: &Profiles, profile: &str) -> Result<Edit, Refusal>;
}
