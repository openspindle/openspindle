//! A setup from an NC file: a plain program, or an export with its setup and editable operations

use openspindle_domain::compile::sections::{SectionKind, SectionMachine, build_program_sections};
use openspindle_domain::import::context::{ImportContext, setup_start, stem, with_library_models};
use openspindle_domain::machines::catalog::definition_of_assembly;
use openspindle_domain::machines::definition::MachineDefinition;
use openspindle_domain::models::composition::{Assembly, Model};
use openspindle_domain::nc::cam_markers::ProgramTools;
use openspindle_domain::nc::tool_comments::program_tools;
use openspindle_domain::operations::operation::{
    FileSource, OperationOverrides, OperationSource, create_operation,
};
use openspindle_domain::setup::composition::{AssemblyModels, SetupModels};
use openspindle_domain::setup::placement::fits_work_area;
use openspindle_domain::setup::setup::{
    Setup, SetupNotice, create_setup, new_assembly, notice, with_program_assembly,
};
use openspindle_nc::gcode::{parse_gcode, source_lines};

use super::fusion::markers::{marked_stock, marker_lines};
use super::fusion::setup::{marked_setup, with_fusion_program, with_marked_placement};
use openspindle_domain::primitives::new_id;
use openspindle_domain::tools::tool::Tool;
use openspindle_domain::tools::tool_table::{BindOptions, bind_tools, described_preferences, local_tools};

use crate::setup_envelope::{
    EnvelopeRead, SETUP_ENVELOPE_VERSION, SetupEnvelope, body_checksum, read_envelope,
};

const EDITED_AFTER_EXPORT: &str = "The program was edited after export: its setup was kept, but it was imported as a single program instead of its editable operations.";

/// What a whole program's operation is called: its toolpath's name when the program has one
/// toolpath section, else its file's name without the extension.
fn program_operation_name(file_name: &str, nc: &str, kit: Option<&MachineDefinition>) -> String {
    let Some(kit) = kit else { return stem(file_name).to_owned() };
    let program = parse_gcode(nc, None, None);
    let sections = build_program_sections(&program, SectionMachine::from(kit), None, &|tool| tool);
    let mut toolpaths = sections.iter().filter(|section| section.kind == SectionKind::Toolpath);
    match (toolpaths.next(), toolpaths.next()) {
        (Some(only), None) => only.name.clone(),
        _ => stem(file_name).to_owned(),
    }
}

/// A program file: its name, its NC and the markers it came with outside its NC.
#[derive(Clone, Copy)]
struct ProgramFile<'a> {
    name: &'a str,
    nc: &'a str,
    markers: Option<&'a str>,
}

/// A setup holding one file operation, named after its toolpath (`program_operation_name`), with the markers it came with
/// outside its NC (`markers`), bound to the setup's tool table: each of the program's tool
/// numbers holds the library tool the program describes for it (`described_preferences`), as its
/// CAM wrote it. Without `described`, what the program says of its tools as its setup's machine
/// reads it. The plate holds the models of `models` its setup uses (`SetupModels::of`), so its
/// machine's kit is found as the workspace finds it, also on a machine model of the user's own
/// (a connected machine's): binding numbers its tools by that kit.
fn file_setup(
    file: ProgramFile<'_>,
    setup: Assembly,
    models: &[Model],
    library: &[Tool],
    numbered: bool,
    described: Option<&ProgramTools>,
) -> Setup {
    let ProgramFile { name, nc, markers } = file;
    let models = SetupModels::of(&setup, models);
    let kit = definition_of_assembly(&setup, &AssemblyModels(&models.0));
    let read;
    let described = match described {
        Some(described) => described,
        None => {
            read = program_tools(nc, kit.and_then(|kit| kit.cam_markers.as_ref()));
            &read
        }
    };
    let source = OperationSource::File(FileSource {
        nc: nc.to_owned(),
        park: true,
        origin: None,
        markers: markers.map(str::to_owned),
    });
    let name = program_operation_name(name, nc, kit);
    let operations = vec![create_operation(&name, source, OperationOverrides::default())];
    let plate = Setup { models, ..create_setup(setup, operations) };
    let Some(operation) = plate.operations.first() else { return plate };
    let locals = local_tools(nc);
    let preferred =
        kit.map(|kit| described_preferences(kit, &locals, library, described, numbered)).unwrap_or_default();
    bind_tools(
        &plate,
        operation,
        &locals,
        BindOptions { preferred: Some(&preferred), library: Some(library) },
    )
    .setup
}

/// A plain program's setup: the setup kept of the empty setup it replaces (with what a Fusion
/// setup's markers say set up from them), else the stock its markers describe, where they put it.
/// Its markers are its NC's and those it came with outside it (`ImportContext::markers`).
fn plain_setup(file_name: &str, text: &str, context: &ImportContext) -> Setup {
    let described = context.described_tools.as_deref();
    let markers = context.markers.as_deref();
    // What was set up on the empty setup wins over the stock the program describes, but for what
    // a Fusion setup's markers say, which it owns: the stock's box, its place, the program's
    // fixtures, the work origin (`with_program_setup`, keeping what the user set there).
    if let Some(setup) = &context.assembly {
        let machine = &context.placement.machine;
        let held: Vec<Model> = context.models.iter().chain(machine).cloned().collect();
        let plate = file_setup(
            ProgramFile { name: file_name, nc: text, markers },
            setup.clone(),
            &held,
            &context.tools,
            context.numbered_tools,
            described,
        );
        let reach = context
            .definition_of(setup)
            .and_then(|kit| kit.work_area())
            .map(|area| area.size())
            .unwrap_or_default();
        let marked = marked_stock(&marker_lines(text, markers), file_name)
            .filter(|marked| marked.fusion.is_some() && fits_work_area(&marked.stock, &reach));
        let pool: Vec<Model> = context.models.to_vec();
        let program = marked.and_then(|marked| marked_setup(&plate, &marked, &pool));
        let (plate, added) = match program {
            Some(program) => (with_program_assembly(&plate, &program, context.now), program.models),
            None => (plate, Vec::new()),
        };
        return with_library_models(plate, context, &added);
    }
    // The stock OpenSpindle's markers describe, where they put it, else the stock its CAM's
    // markers describe; one its machine's work area cannot hold stays unspecified.
    let placement = &context.placement;
    let kit = placement.definition;
    let reach = kit.work_area().map(|area| area.size()).unwrap_or_default();
    let lines = source_lines(text);
    let marked = marked_stock(&marker_lines(text, markers), file_name);
    let described_stock = match &marked {
        Some(marked) => Some(marked.stock.clone()),
        None => kit.cam_markers.and_then(|markers| (markers.stock)(&lines, file_name)),
    };
    // The program's own stock, as a model of the project's; a program without any has none.
    let own_stock = described_stock.filter(|stock| fits_work_area(stock, &reach)).map(|stock| stock.model());
    let from_program = own_stock.is_some();
    let stock = own_stock;
    let setup = new_assembly(setup_start(stock.as_ref(), placement));
    // Where the markers put the stock: set up as its Fusion setup has it, with the fixtures it
    // says hold it, else where the stock markers put it. The part comes after the setup.
    let pool: Vec<Model> = context.models.iter().chain(&stock).cloned().collect();
    let source = AssemblyModels(&pool);
    let (setup, notices) = match &marked {
        Some(marked) => match &marked.fusion {
            Some(fusion) => {
                let placed = with_fusion_program(&setup, marked, fusion, &pool, None);
                (placed.assembly, placed.notices)
            }
            None => (with_marked_placement(&setup, &marked.placement, &source), Vec::new()),
        },
        None => (setup, Vec::new()),
    };
    let held: Vec<Model> = pool.iter().chain(&placement.machine).cloned().collect();
    let mut plate = file_setup(
        ProgramFile { name: file_name, nc: text, markers },
        setup,
        &held,
        &context.tools,
        context.numbered_tools,
        described,
    );
    plate.notices.extend(
        notices.iter().map(|said| SetupNotice { from_program: true, ..notice(&said.message(), context.now) }),
    );
    plate.stock_from_program = from_program;
    with_library_models(plate, context, stock.as_slice())
}

/// Builds a setup from an NC file: a plain program, or an export with its setup and editable
/// operations. A plain program keeps the setup made on the empty setup it replaces, if any, else
/// gets the stock its markers describe, where they put it. An export whose NC body was edited
/// keeps its setup and becomes a single program, with a notice. Exports of other versions are
/// refused.
pub fn import_program(file_name: &str, text: &str, context: &ImportContext) -> Result<Setup, String> {
    let (version, payload, body) = match read_envelope(text)? {
        EnvelopeRead::Plain { .. } => return Ok(plain_setup(file_name, text, context)),
        EnvelopeRead::Carried { version, payload, body } => (version, payload, body),
    };
    let current = SETUP_ENVELOPE_VERSION as f64;
    if version > current {
        return Err("It was exported by a newer version of OpenSpindle.".to_owned());
    }
    if version < current {
        return Err("It was exported by an earlier version of OpenSpindle, which this version cannot read."
            .to_owned());
    }
    let exported =
        SetupEnvelope::parse(&payload).map_err(|error| format!("Its embedded setup is invalid: {error}"))?;
    // The models its occurrences are of, as it was exported with them: the project keeps them.
    let models = SetupModels::of(&exported.assembly, &exported.models);
    if body_checksum(body) != exported.body_checksum {
        let file = ProgramFile { name: file_name, nc: body, markers: None };
        let plate = file_setup(file, exported.assembly, &exported.models, &context.tools, true, None);
        let notices = vec![notice(EDITED_AFTER_EXPORT, context.now)];
        return Ok(Setup { name: exported.name, notices, assists: exported.assists, models, ..plate });
    }
    Ok(Setup {
        id: new_id(),
        name: exported.name,
        assembly: exported.assembly,
        assists: exported.assists,
        tools: exported.tools,
        operations: exported.operations,
        groups: exported.groups,
        notices: Vec::new(),
        example: false,
        stock_from_program: false,
        models,
    })
}
