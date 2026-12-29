//! Applying an import: a plan and its answers as the workspace commands that import them (the
//! import dialog's commit step), and what to say of it.

use std::collections::HashSet;

use super::context::{ImportContext, machine_of};
use super::files::{FileProblem, TransferableOperation, describe_problems};
use super::plan::{
    AS_IS, ImportAnswers, ImportPlan, ImportTarget, PlannedProgram, ProgramAnswer, ProgramOrigin,
    Resolutions, described_setup, planned_operations, program_name,
};
use super::reader::{DescribedSetup, ProgramReader};
use super::setups::{is_empty_placeholder, kept_setup, target_setup};
use crate::machines::catalog::{MACHINE_DEFINITIONS, NO_DEFINITION, definition_for_setup};
use crate::machines::definition::MachineDefinition;
use crate::models::composition::Model;
use crate::nc::tool_comments::program_tools;
use crate::operations::operation::{FileSource, NcOrigin, Operation, OperationSource};
use crate::primitives::{normalize_text, plural};
use crate::setup::setup::Setup;
use crate::tools::tool::Tool;
use crate::tools::tool_table::program_tool;
use crate::workspace::workspace::{WorkspaceCommand, WorkspaceState, apply_command};

/// Operations of one setup named apart: a name taken by the setup's operations or by an earlier
/// one gets its count, "2D Contour9 (2)".
fn named_apart(operations: &mut [TransferableOperation], into: &Setup) {
    let mut taken: HashSet<String> = into.operations.iter().map(|operation| operation.name.clone()).collect();
    for item in operations {
        let name = item.operation.name.clone();
        let mut count = 1;
        while taken.contains(&item.operation.name) {
            count += 1;
            item.operation.name = format!("{name} ({count})");
        }
        taken.insert(item.operation.name.clone());
    }
}

/// What the setups a batch adds bring along: the models their occurrences are of (the Models library's
/// and their stocks'), which the project then keeps.
fn setups_add(plates: Vec<Setup>, select: bool) -> WorkspaceCommand {
    let models: Vec<Model> = plates.iter().flat_map(|plate| plate.models.0.iter().cloned()).collect();
    WorkspaceCommand::SetupsAdd { setups: plates, select: Some(select), models }
}

/// What applying an import did, said once it is applied (`Display`).
#[derive(Debug, Clone, PartialEq)]
pub enum ImportOutcome {
    /// Programs' operations into a new setup, and setups of their own:
    /// "Imported 2 operations into a new setup."
    Imported { operations: usize, setups: usize },
    /// A Fusion setup sent as a new setup's operations.
    SetupImported { setup: String, operations: usize },
    /// A setup updated from the Fusion setup it came from (`program`): how many of its operations
    /// were updated and added, and whether its stock and work origin were set up again; all none:
    /// it was up to date.
    SetupUpdated { setup: String, program: String, updated: usize, added: usize, placed: bool },
}

impl std::fmt::Display for ImportOutcome {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Imported { operations, setups: 0 } => {
                write!(f, "Imported {} into a new setup.", plural(*operations, "operation"))
            }
            Self::Imported { operations: 0, setups: plates } => {
                write!(f, "Imported {}.", plural(*plates, "setup"))
            }
            Self::Imported { operations, setups: plates } => write!(
                f,
                "Imported {} into a new setup, and {}.",
                plural(*operations, "operation"),
                plural(*plates, "setup")
            ),
            Self::SetupImported { setup, operations } => {
                write!(f, "Imported {setup} as {}.", plural(*operations, "operation"))
            }
            Self::SetupUpdated { setup: plate, program, updated, added, placed } => {
                let mut said = Vec::new();
                if *updated > 0 {
                    said.push(format!("updated {}", plural(*updated, "operation")));
                }
                if *added > 0 {
                    said.push(format!("added {}", plural(*added, "operation")));
                }
                if *placed {
                    said.push("set the stock and work origin up again".to_owned());
                }
                if said.is_empty() {
                    return write!(f, "{plate} is up to date with {program} in Autodesk Fusion.");
                }
                let mut text = said.join(", ");
                text.replace_range(..1, &text[..1].to_uppercase());
                write!(f, "{text} from {program} in Autodesk Fusion.")
            }
        }
    }
}

/// Whether setting a setup up from what its program says of its setup again changes it: frames
/// are carried and written exactly, so the setups compare as they are.
fn program_setup_changes(
    plate: &Setup,
    described: &DescribedSetup,
    state: &WorkspaceState,
    context: &ImportContext,
) -> bool {
    let models: Vec<Model> = state.used_models.iter().chain(context.models.iter()).cloned().collect();
    described.0.assembly(plate, &models).is_some_and(|program| program.assembly != plate.assembly)
}

/// What applying an import changes and says.
#[derive(Debug, Clone)]
pub struct ImportChange {
    /// The batch to dispatch, as one change; None when there is nothing to change.
    pub command: Option<WorkspaceCommand>,
    /// The setup to select once the batch is applied, unless it is selected already (and the
    /// section selection to clear then).
    pub select: Option<String>,
    /// What it did, said once it is applied; None when nothing changes.
    pub outcome: Option<ImportOutcome>,
    /// The files that could not be used, in sentences: said with `success`, and after the
    /// workspace's reason when it refuses the batch (`refused`).
    pub problems: Option<String>,
    /// A setup to set up from its program in the batch once the host has made it
    /// (`with_program_setup_at`).
    pub setup: Option<PendingSetup>,
}

impl ImportChange {
    /// What to say when the workspace refuses the batch with `error`.
    pub fn refused(&self, error: &str) -> String {
        match &self.problems {
            Some(problems) => format!("{error} {problems}"),
            None => error.to_owned(),
        }
    }
}

/// A setup to set up from its program once the batch that brings it is made, its part put in by
/// the host (`with_program_setup_at`): the setup, what its program says of its setup, the Models
/// library's models its fixtures are found among besides the project's, and where in the batch's
/// commands it goes (after those before `at`).
#[derive(Debug, Clone)]
pub struct PendingSetup {
    pub setup_id: String,
    pub setup: DescribedSetup,
    pub models: Vec<Model>,
    pub at: usize,
}

/// `command` (the import's batch, or none) with setting `pending`'s setup up from its program
/// (`ProgramSetupSource::setup`) at `pending.at` among its commands, worked out against the
/// workspace as the commands before it leave it; the batch as it is where that leaves the setup as
/// it is. Refused as the workspace refuses those commands.
pub fn with_program_setup_at(
    state: &WorkspaceState,
    command: Option<WorkspaceCommand>,
    pending: &PendingSetup,
    now: f64,
) -> Result<Option<WorkspaceCommand>, String> {
    let mut commands = match command {
        Some(WorkspaceCommand::Batch { commands }) => commands,
        Some(other) => vec![other],
        None => Vec::new(),
    };
    let at = pending.at.min(commands.len());
    let before = WorkspaceCommand::Batch { commands: commands[..at].to_vec() };
    let after = apply_command(state, &before, now)?;
    let models: Vec<Model> = after.used_models.iter().chain(&pending.models).cloned().collect();
    let program = after
        .setups
        .iter()
        .find(|plate| plate.id == pending.setup_id)
        .and_then(|plate| pending.setup.0.assembly(plate, &models));
    if let Some(program) = program {
        let setup = WorkspaceCommand::SetupProgramAssembly {
            setup_id: pending.setup_id.clone(),
            program: Box::new(program),
        };
        commands.insert(at, setup);
    }
    Ok((!commands.is_empty()).then_some(WorkspaceCommand::Batch { commands }))
}

/// A new setup made of a program from a Fusion setup, set up from it again in the batch that
/// adds it, at `at` among its commands: after the part that comes with it (which the host puts
/// before this), so a work origin on the part can be on it. None for a program whose setup does
/// not place its stock (`ProgramSetupSource::owns_stock`), as one without Fusion's setup markers.
fn setup_again(
    plate: &Setup,
    program: Option<&PlannedProgram>,
    context: &ImportContext,
    at: usize,
) -> Option<PendingSetup> {
    let setup = program?.setup.clone().filter(|setup| setup.0.owns_stock())?;
    Some(PendingSetup { setup_id: plate.id.clone(), setup, models: context.models.to_vec(), at })
}

/// Whether an operation's origin is of the kind `origin` is, in its document: by the
/// document's lineage id. A document without one (never saved) is no document an import finds
/// again; a name is no identity.
fn same_document(kept: &NcOrigin, origin: &ProgramOrigin) -> bool {
    let known = |id: &Option<String>| id.clone().filter(|id| !id.is_empty());
    let document = matches!((known(&kept.document_id), known(&origin.document_id)), (Some(kept), Some(sent)) if kept == sent);
    kept.kind == origin.kind && document
}

/// Whether an operation came from the Fusion setup `origin` is (by its document's lineage id and
/// the setup's id): its origin, when it did.
fn setup_origin<'a>(operation: &'a Operation, origin: &ProgramOrigin) -> Option<&'a NcOrigin> {
    let OperationSource::File(FileSource { origin: Some(kept), .. }) = &operation.source else { return None };
    (same_document(kept, origin) && kept.program_id.is_some() && kept.program_id == origin.program_id)
        .then_some(kept)
}

/// The setup made of the sent setup `origin` before: the first with an operation of it.
pub fn setup_from_program<'a>(state: &'a WorkspaceState, origin: &ProgramOrigin) -> Option<&'a Setup> {
    state
        .setups
        .iter()
        .map(|plate| &**plate)
        .find(|plate| plate.operations.iter().any(|operation| setup_origin(operation, origin).is_some()))
}

/// How a setup's operations of the sent setup had their issues resolved: the first of each rule.
pub fn setup_resolutions(plate: &Setup, origin: &ProgramOrigin) -> Resolutions {
    let mut resolutions = Resolutions::new();
    for kept in plate.operations.iter().filter_map(|operation| setup_origin(operation, origin)) {
        for (rule, resolution) in &kept.resolutions {
            resolutions.entry(rule.clone()).or_insert(*resolution);
        }
    }
    resolutions
}

/// Imports a sent Fusion setup (a plan whose target is
/// `ImportTarget::Setup`), in one change. A sent setup can come as several programs (one per tool,
/// as Fusion for Personal Use posts a setup that changes tools), taken together as one, its
/// setup as the first describes it. Into a new setup: one operation per toolpath. Into the
/// setup made of it before, split as its operations of it were: each of them takes its part's
/// new NC (its name, tools and settings stay), a part it lacks is added, one no longer in the
/// program stays as it is and is named, and the setup is set up as the program describes it now
/// (`with_program_setup`).
fn apply_setup(
    reader: &dyn ProgramReader,
    plan: &ImportPlan,
    answers: &ImportAnswers,
    state: &WorkspaceState,
    context: &ImportContext,
) -> Result<ImportChange, String> {
    let ImportTarget::Setup { setup_id: plate_id, new_setup: new_plate, resolutions } = &plan.target else {
        return Err("Send the Fusion setup again.".to_owned());
    };
    let Some(program) = plan.programs.first() else {
        return Err(describe_problems(&plan.problems));
    };
    let Some(origin) = &program.origin else {
        return Err("Send the Fusion setup again.".to_owned());
    };
    let imports = ImportContext { numbered_tools: false, ..context.clone() };
    // Each program's issues resolved as before and as answered now.
    let resolved = |index: usize| {
        let mut resolved = resolutions.clone();
        if let Some(answer) = answers.programs.get(index) {
            resolved.extend(answer.resolutions.iter().map(|(rule, resolution)| (rule.clone(), *resolution)));
        }
        resolved
    };
    // The operations of all the plan's programs (a sent setup's, one per tool, come as several).
    let all_operations = |kit: &MachineDefinition| {
        let mut operations = Vec::new();
        for (index, program) in plan.programs.iter().enumerate() {
            let answer = ProgramAnswer { resolutions: resolved(index) };
            operations.extend(planned_operations(reader, program, &answer, &imports, kit)?);
        }
        Ok::<_, String>(operations)
    };
    let plate = plate_id
        .as_deref()
        .and_then(|id| state.setups.iter().map(|plate| &**plate).find(|plate| plate.id == id));
    let Some(plate) = plate else {
        // A new setup, named after the setup.
        let Some(into) = new_plate.as_deref() else {
            return Err("The setup this Fusion setup was sent to before no longer exists.".to_owned());
        };
        let operations = all_operations(definition_for_setup(into).ok_or(NO_DEFINITION)?)?;
        let mut commands = vec![setups_add(
            vec![Setup { name: normalize_text(&origin.program_name), ..into.clone() }],
            true,
        )];
        commands.extend(operations.iter().cloned().map(
            |TransferableOperation { operation, preferred_tools }| WorkspaceCommand::OperationAdd {
                setup_id: into.id.clone(),
                operation,
                preferred_tools: Some(preferred_tools.into_iter().collect()),
                index: None,
            },
        ));
        let setup = setup_again(into, Some(program), context, commands.len());
        return Ok(ImportChange {
            command: Some(WorkspaceCommand::Batch { commands }),
            select: Some(into.id.clone()),
            outcome: Some(ImportOutcome::SetupImported {
                setup: origin.program_name.clone(),
                operations: operations.len(),
            }),
            problems: None,
            setup,
        });
    };
    let kept: Vec<&Operation> =
        plate.operations.iter().filter(|operation| setup_origin(operation, origin).is_some()).collect();
    let operations = all_operations(definition_for_setup(plate).ok_or(NO_DEFINITION)?)?;
    let part_of = |source: &OperationSource| match source {
        OperationSource::File(FileSource { origin: Some(origin), .. }) => {
            origin.part.as_ref().map(|part| part.name.clone())
        }
        _ => None,
    };
    let mut commands = Vec::new();
    let (mut updated, mut added, mut matched) = (0, 0, Vec::new());
    // The operation `existing` with the NC `planned` has now, unless it has it already.
    let mut update = |existing: &Operation, planned: &FileSource, commands: &mut Vec<WorkspaceCommand>| {
        let OperationSource::File(source) = &existing.source else { return };
        if source.nc != planned.nc || source.origin != planned.origin || source.markers != planned.markers {
            updated += 1;
            commands.push(WorkspaceCommand::OperationSource {
                setup_id: plate.id.clone(),
                operation_id: existing.id.clone(),
                source: OperationSource::File(FileSource {
                    nc: planned.nc.clone(),
                    origin: planned.origin.clone(),
                    markers: planned.markers.clone(),
                    ..source.clone()
                }),
                expected_revision: Some(existing.revision),
            });
        }
    };
    let mut planned_sources: Vec<(Option<String>, FileSource)> = Vec::new();
    for TransferableOperation { operation: planned, preferred_tools } in operations {
        let part = part_of(&planned.source);
        // By its part; a program of one toolpath comes whole, as the one operation without one.
        let existing = kept
            .iter()
            .find(|operation| !matched.contains(&operation.id) && part_of(&operation.source) == part);
        match (existing, &planned.source) {
            (Some(existing), OperationSource::File(planned_source)) => {
                matched.push(existing.id.clone());
                update(existing, planned_source, &mut commands);
                planned_sources.push((part, planned_source.clone()));
            }
            _ => {
                if let OperationSource::File(planned_source) = &planned.source {
                    planned_sources.push((part, planned_source.clone()));
                }
                added += 1;
                commands.push(WorkspaceCommand::OperationAdd {
                    setup_id: plate.id.clone(),
                    operation: planned,
                    preferred_tools: Some(preferred_tools.into_iter().collect()),
                    index: None,
                });
            }
        }
    }
    // Copies of an operation (imported more than once before) take its part's NC too.
    let copies: Vec<&Operation> =
        kept.iter().copied().filter(|operation| !matched.contains(&operation.id)).collect();
    for existing in copies {
        let part = part_of(&existing.source);
        if let Some((_, planned_source)) = planned_sources.iter().find(|(planned, _)| *planned == part) {
            matched.push(existing.id.clone());
            update(existing, planned_source, &mut commands);
        }
    }
    let mut placed = false;
    let mut setup = None;
    if let Some(described) = &program.setup {
        placed = program_setup_changes(plate, described, state, context);
        if placed {
            let at = commands.len();
            setup = Some(PendingSetup {
                setup_id: plate.id.clone(),
                setup: described.clone(),
                models: context.models.to_vec(),
                at,
            });
        }
    }
    let gone: Vec<&str> = kept
        .iter()
        .filter(|operation| !matched.contains(&operation.id))
        .map(|operation| operation.name.as_str())
        .collect();
    let outcome = ImportOutcome::SetupUpdated {
        setup: plate.name.clone(),
        program: origin.program_name.clone(),
        updated,
        added,
        placed,
    };
    let sent = &origin.program_name;
    let problems = match gone.as_slice() {
        [] => None,
        [one] => Some(format!("{one} is no longer in {sent} in Autodesk Fusion, so it was left as it is.")),
        many => Some(format!(
            "{} are no longer in {sent} in Autodesk Fusion, so they were left as they are.",
            many.join(", ")
        )),
    };
    Ok(ImportChange {
        command: (!commands.is_empty()).then_some(WorkspaceCommand::Batch { commands }),
        select: Some(plate.id.clone()),
        outcome: Some(outcome),
        problems,
        setup,
    })
}

/// The tools `command` binds (its operations' preferred tools) that the project does not have:
/// those of `catalog`, and the tools `plan`'s programs describe and none fits
/// (`program_tool`), read as each machine's CAM markers or as Fusion's comments say them.
pub fn tools_to_add(
    command: &WorkspaceCommand,
    plan: &ImportPlan,
    state: &WorkspaceState,
    catalog: &[Tool],
) -> Vec<Tool> {
    fn bound(command: &WorkspaceCommand, ids: &mut Vec<String>) {
        match command {
            WorkspaceCommand::Batch { commands } => commands.iter().for_each(|command| bound(command, ids)),
            WorkspaceCommand::OperationAdd { preferred_tools: Some(tools), .. } => {
                ids.extend(tools.iter().map(|(_, id)| id.clone()));
            }
            _ => {}
        }
    }
    let mut ids = Vec::new();
    bound(command, &mut ids);
    ids.retain(|id| !state.tools.iter().any(|tool| &tool.id == id));
    ids.sort();
    ids.dedup();
    if ids.is_empty() {
        return Vec::new();
    }
    let markers = std::iter::once(None).chain(MACHINE_DEFINITIONS.iter().map(|kit| kit.cam_markers.as_ref()));
    let described: Vec<Tool> = markers
        .flat_map(|markers| plan.programs.iter().map(move |program| program_tools(&program.text, markers)))
        .flat_map(|tools| tools.into_values())
        .filter_map(|described| program_tool(&described))
        .collect();
    ids.iter()
        .filter_map(|id| catalog.iter().chain(&described).find(|tool| &tool.id == id).cloned())
        .collect()
}

/// Imports planned files as answered (read by `reader`), in one change (the import dialog's commit
/// step, and an import with nothing to ask with `as_is_answers`): the programs as operations of a
/// new setup, which is then on show, set up as the plan starts new ones (`new_setup`) or as the
/// first program describes; it takes the place of the empty setup a new project starts with,
/// keeping what is set up there (`kept_setup`). No setup already in the project changes. Setups
/// exported with their setup come as setups of their own, selected when no program came along. A
/// refusal, such as the 100-operation limit, adds none of them. A plan that updates an operation
/// replaces its NC instead, and a Fusion setup's updates the setup made of it (`apply_setup`).
/// `context` is `import_context`'s. Fails with what to say when there is nothing to change but
/// problems, or the operation to update cannot be.
pub fn apply_import(
    reader: &dyn ProgramReader,
    plan: &ImportPlan,
    answers: &ImportAnswers,
    state: &WorkspaceState,
    context: &ImportContext,
) -> Result<ImportChange, String> {
    let numbered_tools = match &plan.target {
        ImportTarget::Setup { .. } => return apply_setup(reader, plan, answers, state, context),
        ImportTarget::NewSetup { numbered_tools, .. } => *numbered_tools,
    };
    let new_plate = match &plan.target {
        ImportTarget::NewSetup { new_setup: new_plate, .. } => new_plate.as_deref(),
        ImportTarget::Setup { .. } => None,
    };
    let imports = if numbered_tools {
        context.clone()
    } else {
        ImportContext { numbered_tools: false, ..context.clone() }
    };
    // The programs go to a new setup, set up as the first program describes, on what is set up
    // on the empty setup it takes the place of.
    let empty = state.setups.iter().map(|plate| &**plate).find(|plate| is_empty_placeholder(plate));
    let into = match new_plate {
        Some(plate) => plate.clone(),
        None => {
            let set_up = match empty {
                Some(empty) => ImportContext {
                    placement: machine_of(empty).ok_or(NO_DEFINITION)?,
                    assembly: kept_setup(empty).cloned(),
                    ..imports.clone()
                },
                None => imports.clone(),
            };
            described_setup(reader, plan, &set_up).unwrap_or_else(|| target_setup(empty, &imports, true))
        }
    };
    let kit = definition_for_setup(&into).ok_or(NO_DEFINITION)?;
    let mut problems = plan.problems.clone();
    let mut operations = Vec::new();
    for (index, program) in plan.programs.iter().enumerate() {
        let answer = answers.programs.get(index).unwrap_or(&AS_IS);
        match planned_operations(reader, program, answer, &imports, kit) {
            Ok(planned) => operations.extend(planned),
            Err(message) => problems.push(FileProblem { file_name: program.file_name.clone(), message }),
        }
    }
    named_apart(&mut operations, &into);
    let mut commands = Vec::new();
    let mut select = None;
    let mut setup = None;
    if !operations.is_empty() {
        select = Some(into.id.clone());
        // A setup without a name yet takes the first program's.
        let name = if into.name.is_empty() {
            plan.programs.first().map(program_name).unwrap_or_default()
        } else {
            into.name.clone()
        };
        commands.push(setups_add(vec![Setup { name, ..into.clone() }], true));
        for TransferableOperation { operation, preferred_tools } in operations.iter().cloned() {
            commands.push(WorkspaceCommand::OperationAdd {
                setup_id: into.id.clone(),
                operation,
                preferred_tools: Some(preferred_tools.into_iter().collect()),
                index: None,
            });
        }
        setup = setup_again(&into, plan.programs.first(), context, commands.len());
    }
    if !plan.setups.is_empty() {
        commands.push(setups_add(plan.setups.clone(), operations.is_empty()));
    }
    let problems = (!problems.is_empty()).then(|| describe_problems(&problems));
    if commands.is_empty() {
        return match problems {
            Some(problems) => Err(problems),
            None => {
                Ok(ImportChange { command: None, select: None, outcome: None, problems: None, setup: None })
            }
        };
    }
    Ok(ImportChange {
        command: Some(WorkspaceCommand::Batch { commands }),
        select,
        outcome: Some(ImportOutcome::Imported { operations: operations.len(), setups: plan.setups.len() }),
        problems,
        setup,
    })
}
