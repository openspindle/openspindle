//! The codes of the Z1's NC as its firmware handles them, and codes CAM programs may contain that
//! it does not run. They are one data file, `nc-codes.json`, read once.

use std::sync::LazyLock;

use openspindle_nc::glossary::NcGlossaryEntry;

/// The Z1's NC codes (`nc-codes.json`), each with the firmware source that handles it.
// A file compiled into the binary that does not parse is a defect of the build, not a state.
#[allow(clippy::expect_used)]
pub static Z1_GLOSSARY: LazyLock<Vec<NcGlossaryEntry>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("nc-codes.json")).expect("nc-codes.json is the Z1's NC codes")
});
