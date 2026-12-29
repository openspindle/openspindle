//! Where a setup's machining cuts, as probing fits to it and the viewer
//! outlines it.

use std::cell::OnceCell;

use super::cutting_bounds::{stock_work_area, toolpath_bounds_of};
use crate::machines::catalog::{NO_DEFINITION, definition_for_setup};
use crate::machines::definition::MachineDefinition;
use crate::operations::kept_nc::machining_programs;
use crate::setup::active::active_setup;
use crate::setup::setup::Setup;

pub use super::cutting_bounds::{
    BedXY, CoveredWorkArea, ToolpathBounds, ToolpathBoundsResult, WorkArea, WorkAreaCovers, WorkAreaResult,
    cuts, cutting_bounds, round_outward, work_area_on_stock,
};

/// Where a setup's machining cuts, as probing fits to it, measured from the NC of its operations
/// outside the setup phase (`machining_programs`) when first read: a probing method reads it only
/// where it needs it.
pub struct SetupMachining<'a> {
    plate: &'a Setup,
    kit: &'a MachineDefinition,
    programs: OnceCell<Vec<Option<String>>>,
    bounds: OnceCell<ToolpathBoundsResult>,
}

impl SetupMachining<'_> {
    fn programs(&self) -> &[Option<String>] {
        self.programs.get_or_init(|| machining_programs(&active_setup(self.plate), self.kit))
    }

    /// The toolpath bounds, in work coordinates (`setup_toolpath_bounds`).
    pub fn toolpath(&self) -> ToolpathBoundsResult {
        self.bounds.get_or_init(|| toolpath_bounds_of(&self.kit.tool_numbers, self.programs())).clone()
    }

    /// The work area for probing (`setup_work_area`).
    pub fn work_area(&self) -> WorkAreaResult {
        match self.toolpath() {
            Ok(bounds) => work_area_on_stock(&bounds, self.plate),
            Err(reason) if !self.programs().is_empty() => Err(reason),
            Err(_) => stock_work_area(self.plate),
        }
    }
}

/// A setup's machining on its machine (`SetupMachining`): the NC of the operations it machines
/// (`active_setup`) resolved and measured once, when first read.
pub fn setup_machining<'a>(plate: &'a Setup, kit: &'a MachineDefinition) -> SetupMachining<'a> {
    SetupMachining { plate, kit, programs: OnceCell::new(), bounds: OnceCell::new() }
}

/// Where a setup's machining cuts, in work coordinates: the cutting bounds of every operation
/// outside the setup phase (probing and scans are left out), each measured from its own NC, so a
/// setup operation can use them while its setup compiles. The one definition of a setup's
/// toolpath extent: the viewer outlines it and snaps to it, and the probing operations fit to it.
pub fn setup_toolpath_bounds(plate: &Setup) -> ToolpathBoundsResult {
    let kit = definition_for_setup(plate).ok_or(NO_DEFINITION)?;
    setup_machining(plate, kit).toolpath()
}

/// The setup's work area for probing: its toolpath bounds on the stock, or the whole stock when
/// the setup has no machining operations to fit to.
pub fn setup_work_area(plate: &Setup) -> WorkAreaResult {
    let kit = definition_for_setup(plate).ok_or(NO_DEFINITION)?;
    setup_machining(plate, kit).work_area()
}
