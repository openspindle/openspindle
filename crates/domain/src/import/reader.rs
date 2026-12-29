//! What reads programs for an import: the file formats it knows, behind the workflow, which
//! `openspindle-formats` implements.

use std::sync::Arc;

use crate::models::composition::Model;
use crate::setup::setup::{ProgramAssembly, Setup};

use super::context::ImportContext;

/// Reads the programs an import plans and applies.
pub trait ProgramReader: Send + Sync {
    /// The setup a program makes (`file_name`, its `text`, with `context.markers` beside it), as
    /// `context` sets it up, everything a setup must satisfy checked; why not, where it cannot be
    /// used.
    fn setup(&self, file_name: &str, text: &str, context: &ImportContext) -> Result<Setup, String>;
    /// Whether `text` carries an exported setup (its envelope), which imports as that setup.
    fn carries_setup(&self, text: &str) -> bool;
    /// What the program (`text`, with `markers` it came with outside it) says of its setup, read
    /// once when it is planned; None for a program that says none.
    fn described_setup(&self, file_name: &str, text: &str, markers: Option<&str>) -> Option<DescribedSetup>;
}

/// What a program says of its setup, as its reader read it: worked out against a setup when the
/// import is applied.
#[derive(Debug, Clone)]
pub struct DescribedSetup(pub Arc<dyn ProgramSetupSource>);

/// A program's setup as it describes it (its stock markers, its CAM setup).
pub trait ProgramSetupSource: Send + Sync + std::fmt::Debug {
    /// Whether its CAM setup places the stock, not its stock markers alone: a new setup made of
    /// the program is set up from it again once its part is in.
    fn owns_stock(&self) -> bool;
    /// `setup` set up as it says, against `setup` as it is (`models` those its fixtures are found
    /// among); None where it leaves the setup as it is.
    fn assembly(&self, plate: &Setup, models: &[Model]) -> Option<ProgramAssembly>;
}
