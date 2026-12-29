//! What importing reads programs with (`ProgramReader`): NC programs, plain or carrying an
//! exported setup, with OpenSpindle's stock markers and an Autodesk Fusion setup's.

use std::sync::Arc;

use openspindle_domain::import::context::ImportContext;
use openspindle_domain::import::reader::{DescribedSetup, ProgramReader, ProgramSetupSource};
use openspindle_domain::models::composition::Model;
use openspindle_domain::setup::setup::{ProgramAssembly, Setup};

use super::files::program_setup;
use super::fusion::markers::{MarkedStock, marked_stock, marker_lines};
use super::fusion::setup::marked_setup;
use crate::setup_envelope::carries_setup;

/// The file formats' reader of programs to import.
pub struct Reader;

impl ProgramReader for Reader {
    fn setup(&self, file_name: &str, text: &str, context: &ImportContext) -> Result<Setup, String> {
        program_setup(file_name, text, context)
    }

    fn carries_setup(&self, text: &str) -> bool {
        carries_setup(text)
    }

    /// Its stock markers, with its Fusion setup's (`marked_stock`).
    fn described_setup(&self, file_name: &str, text: &str, markers: Option<&str>) -> Option<DescribedSetup> {
        let marked = marked_stock(&marker_lines(text, markers), file_name)?;
        Some(DescribedSetup(Arc::new(MarkedSetup(marked))))
    }
}

/// A program's setup as its markers describe it.
#[derive(Debug)]
struct MarkedSetup(MarkedStock);

impl ProgramSetupSource for MarkedSetup {
    /// With an Autodesk Fusion setup's markers (`MarkedStock::fusion`).
    fn owns_stock(&self) -> bool {
        self.0.fusion.is_some()
    }

    fn assembly(&self, plate: &Setup, models: &[Model]) -> Option<ProgramAssembly> {
        marked_setup(plate, &self.0, models)
    }
}
