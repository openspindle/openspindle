//! The codes of a machine's NC, as its glossary lists them.

use serde::{Deserialize, Serialize};

/// Where a glossary entry is listed: what its code is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NcGlossaryGroup {
    Motion,
    PlaneUnits,
    Coordinates,
    SpindleTool,
    Probing,
    Accessories,
    Program,
    Settings,
    Words,
}

impl NcGlossaryGroup {
    /// Its heading (`NC_GLOSSARY_GROUPS[group]`).
    pub const fn label(self) -> &'static str {
        match self {
            Self::Motion => "Motion",
            Self::PlaneUnits => "Planes, units and modes",
            Self::Coordinates => "Coordinates and offsets",
            Self::SpindleTool => "Spindle and tools",
            Self::Probing => "Probing",
            Self::Accessories => "Accessories",
            Self::Program => "Program flow",
            Self::Settings => "Machine settings",
            Self::Words => "Words",
        }
    }
}

/// Each group with its heading, in the order the glossary lists them.
pub const NC_GLOSSARY_GROUPS: [(NcGlossaryGroup, &str); 9] = [
    (NcGlossaryGroup::Motion, NcGlossaryGroup::Motion.label()),
    (NcGlossaryGroup::PlaneUnits, NcGlossaryGroup::PlaneUnits.label()),
    (NcGlossaryGroup::Coordinates, NcGlossaryGroup::Coordinates.label()),
    (NcGlossaryGroup::SpindleTool, NcGlossaryGroup::SpindleTool.label()),
    (NcGlossaryGroup::Probing, NcGlossaryGroup::Probing.label()),
    (NcGlossaryGroup::Accessories, NcGlossaryGroup::Accessories.label()),
    (NcGlossaryGroup::Program, NcGlossaryGroup::Program.label()),
    (NcGlossaryGroup::Settings, NcGlossaryGroup::Settings.label()),
    (NcGlossaryGroup::Words, NcGlossaryGroup::Words.label()),
];

/// Whether the machine acts on a code, accepts it to no effect, or does not know it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NcSupport {
    Runs,
    Ignored,
    Unsupported,
}

/// A code of a machine's NC, as its glossary lists it: what the machine does with it, and a
/// block that uses it, which tells whether operations that contain it combine. Glossaries are
/// data files, read once.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NcGlossaryEntry {
    /// Where the machine's firmware handles it, as a source file and line. Data only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// The code as programs write it: "G38.2", "M851", or a word's letter.
    pub code: String,
    pub name: String,
    pub description: String,
    /// The words it takes, space separated: "X Y Z F".
    pub words: String,
    /// One block that uses it, as a CAM program writes it.
    pub example: String,
    pub group: NcGlossaryGroup,
    pub machine: NcSupport,
}
