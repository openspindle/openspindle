//! Importing setups sent from Autodesk Fusion, and updating the setups made of them
//!
//! `FusionProgram`, a program the add-in posted, is its wire protocol's
//! (`crate::platform::fusion`).

pub mod markers;
pub mod naming;
pub mod placement;
pub mod sent_design;
pub mod setup;

use std::sync::Arc;

use openspindle_domain::machines::catalog::{NO_DEFINITION, definition_for_setup};
use openspindle_domain::machines::definition::MachineDefinition;
use openspindle_domain::operations::operation::{NcOriginKind, OperationSource};
use openspindle_domain::setup::setup::Setup;
use openspindle_domain::workspace::workspace::WorkspaceState;
use openspindle_rules::RuleSettings;

pub use crate::platform::fusion::FusionProgram;

use openspindle_domain::import::apply::{setup_from_program, setup_resolutions};
use openspindle_domain::import::plan::{ImportPlan, ImportTarget, ProgramOrigin, ProgramText, plan_programs};

use super::files::program_markers;
use super::program::import_program;
use super::reader::Reader;
use openspindle_domain::import::context::ImportContext;

/// The setup a sent Fusion setup's program starts, when it goes to a new one: set up as the program
/// describes (its NC's markers and its sidecar's), named after it, without its operation or
/// tools, which importing adds: the library tools the program's descriptions of its tools fit.
pub fn fusion_setup(program: &FusionProgram, context: &ImportContext) -> Result<Setup, String> {
    let mut imported = import_program(
        &program.file_name,
        &program.contents,
        &ImportContext {
            tools: Arc::new(Vec::new()),
            markers: program_markers(program.sidecar.as_deref()),
            ..context.clone()
        },
    )?;
    let plain = match imported.operations.as_slice() {
        [operation] => {
            matches!(&operation.source, OperationSource::File(source) if source.nc == program.contents)
        }
        _ => false,
    };
    if !plain {
        return Err("The Fusion post must produce plain NC without an OpenSpindle setup envelope.".to_owned());
    }
    let notices = std::mem::take(&mut imported.notices);
    let plate =
        Setup { name: program.name.clone(), operations: Vec::new(), tools: Vec::new(), notices, ..imported };
    plate.validate().map_err(|invalid| invalid.0)?;
    Ok(plate)
}

/// Where a sent Fusion setup's program came from, which its operations keep to be updated from:
/// the setup, by its document's lineage id and its id there.
pub fn fusion_origin(program: &FusionProgram) -> ProgramOrigin {
    ProgramOrigin {
        kind: NcOriginKind::Fusion,
        document_id: program.document_id.clone(),
        document_name: program.document_name.clone(),
        program_id: Some(program.operation_id),
        program_name: program.name.clone(),
        operations: program.operations.clone(),
    }
}

/// The program as the one text a plan reads, with the markers of its sidecar.
fn fusion_text(program: &FusionProgram) -> Vec<ProgramText> {
    vec![ProgramText {
        file_name: program.file_name.clone(),
        text: program.contents.clone(),
        origin: Some(fusion_origin(program)),
        markers: program_markers(program.sidecar.as_deref()),
    }]
}

/// The setup a Fusion setup sent with Send to OpenSpindle was sent to before (its operations
/// keep the setup as their origin), which sending it again updates.
pub fn fusion_send_setup<'a>(program: &FusionProgram, state: &'a WorkspaceState) -> Option<&'a Setup> {
    setup_from_program(state, &fusion_origin(program))
}

/// A Fusion setup sent with Send to OpenSpindle, planned for importing split by toolpath: into
/// `setup`, the setup it was sent to before (`fusion_send_setup` of its first program), updating
/// its operations of it, or into a new setup set up as the first program describes. The setup
/// comes as one program of all its toolpaths, or as several in its order (one per tool, as Fusion
/// for Personal Use posts a setup that changes tools), all identified as the setup; each is read
/// from a fresh start, as Fusion posts it whole. Only their issues are asked about, resolved as
/// before where they were.
pub fn plan_fusion_send(
    programs: &[FusionProgram],
    plate: Option<&Setup>,
    context: &ImportContext,
    kit: &MachineDefinition,
    settings: &RuleSettings,
) -> Result<ImportPlan, String> {
    let Some(first) = programs.first() else {
        return Err("Send the Fusion setup from Autodesk Fusion again.".to_owned());
    };
    let origin = fusion_origin(first);
    let (new_plate, resolutions, kit) = match plate {
        Some(plate) => {
            (None, setup_resolutions(plate, &origin), definition_for_setup(plate).ok_or(NO_DEFINITION)?)
        }
        None => (Some(Box::new(fusion_setup(first, context)?)), Default::default(), kit),
    };
    let imports = ImportContext { numbered_tools: false, ..context.clone() };
    // What each program's issues are filtered by: those resolved before.
    let resolved = ImportTarget::Setup { setup_id: None, new_setup: None, resolutions: resolutions.clone() };
    let target = ImportTarget::Setup {
        setup_id: plate.map(|plate| plate.id.clone()),
        new_setup: new_plate,
        resolutions,
    };
    let mut plan = ImportPlan { programs: Vec::new(), setups: Vec::new(), problems: Vec::new(), target };
    for program in programs {
        let mut one = plan_programs(&Reader, fusion_text(program), &imports, kit, settings, resolved.clone());
        plan.programs.append(&mut one.programs);
        plan.setups.append(&mut one.setups);
        plan.problems.append(&mut one.problems);
    }
    Ok(plan)
}
