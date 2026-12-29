//! What a model is for: a tag only. It groups models in the library and picks their icons;
//! nothing is placed, drawn, collided or matched by it. A fixture is a model tagged Fixture, and
//! the machine (its bed, its anchors, its tool setter) a model tagged Machine. What an occurrence is in
//! its setup (its stock, its part, its work origin) its setup's roles say (`Setup`).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Category {
    Machine,
    Fixture,
}

impl Category {
    /// Every category, in the order the library lists them.
    pub const ALL: [Category; 2] = [Category::Machine, Category::Fixture];
}
