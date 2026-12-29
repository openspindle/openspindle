//! KiCad: a board plotted to the Gerber and drill files PCB operations take.

use crate::project::PcbSource;

/// What plotting a KiCad board made: its Gerber and drill files with something on them, none
/// linked to a file on disk, and what the user should know about them, a sentence each.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct KicadPlot {
    pub files: Vec<PcbSource>,
    pub notes: Vec<String>,
}
