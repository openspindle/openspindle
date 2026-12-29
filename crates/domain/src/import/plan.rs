//! Planning an import: programs read, with what importing asks about each, then the operations a
//! program becomes as answered (`apply` makes the change).

use std::sync::{Arc, LazyLock};

use indexmap::IndexMap;
use openspindle_rules::{RuleRun, RuleSettings, run_rules};

use super::context::{ImportContext, stem};
use super::files::{FileProblem, TransferableOperation, transferable};
use super::reader::{DescribedSetup, ProgramReader};
use crate::design_rules::program_rules::{
    FRESH_START, ProgramFinding, ProgramStart, Resolution, program_end, resolve_program,
};
use crate::machines::definition::MachineDefinition;
use crate::nc::tool_comments::program_tools;
use crate::operations::operation::{
    CamOperation, Feeds, NcOrigin, NcOriginKind, NcOriginPart, OperationSource,
};
use crate::post_processing::split::{SplitPart, split_parts, split_program};
use crate::primitives::normalize_text;
use crate::rules::rules::rules_of;
use crate::rules::stages::{ProgramStage, program_subject};
use crate::setup::setup::Setup;
use openspindle_nc::program_lines::program_lines;

/// How a program rule's issue is resolved, by rule id, in the order they were chosen.
pub type Resolutions = IndexMap<String, Resolution>;

/// Where a program came from, which its operations keep to be updated from there (`NcOrigin`),
/// without how importing made them of it.
#[derive(Debug, Clone, PartialEq)]
pub struct ProgramOrigin {
    pub kind: NcOriginKind,
    pub document_id: Option<String>,
    pub document_name: String,
    pub program_id: Option<i64>,
    pub program_name: String,
    /// The operations its CAM posted it of, in their order, each with its speeds and feedrates.
    pub operations: Vec<CamOperation>,
}

impl ProgramOrigin {
    /// The origin an operation keeps: this, the part of the program it is, how its issues were
    /// resolved, and the speeds and feedrates of the CAM operation it is (`feeds`).
    pub fn with(
        &self,
        part: Option<NcOriginPart>,
        resolutions: Resolutions,
        feeds: Option<Feeds>,
    ) -> NcOrigin {
        NcOrigin {
            kind: self.kind,
            document_id: self.document_id.clone(),
            document_name: self.document_name.clone(),
            program_id: self.program_id,
            program_name: self.program_name.clone(),
            part,
            resolutions,
            feeds,
        }
    }

    /// The speeds and feedrates of the CAM operation the program's part `index` of `parts` is
    /// (None: the program whole): the operation at its place in the program, where the program is
    /// as many parts as its CAM posted operations and the part is named as the operation is; the
    /// program's one operation for a program whole of one. None otherwise.
    pub fn feeds(&self, parts: &[SplitPart], index: Option<usize>) -> Option<Feeds> {
        match index {
            None => match self.operations.as_slice() {
                [only] => Some(only.feeds),
                _ => None,
            },
            Some(index) => {
                if self.operations.len() != parts.len() {
                    return None;
                }
                let (part, operation) = (parts.get(index)?, self.operations.get(index)?);
                (normalize_text(&part.name) == normalize_text(&operation.name)).then_some(operation.feeds)
            }
        }
    }
}

/// A program to import, read: what the machine it is for would not run as written, and its parts.
#[derive(Debug, Clone)]
pub struct PlannedProgram {
    pub file_name: String,
    pub text: String,
    /// Where it came from, for a program that can be updated from there; None for a file.
    pub origin: Option<ProgramOrigin>,
    /// What the programs before it in the import leave set, as a CAM exporting one per operation
    /// counts on.
    pub start: ProgramStart,
    /// What the machine's rules the project reports find in it that they can change; what they
    /// can change nothing about waits for the design rule check.
    pub issues: Vec<ProgramFinding>,
    /// The parts it splits into, one per toolpath; none for a program that does not split.
    pub split: Vec<SplitPart>,
    /// What it says of its setup (its stock markers, an Autodesk Fusion setup's), as its reader
    /// read it when it was planned; None for a program that says none. The setup it goes to is set
    /// up from it again (`with_program_setup_at`).
    pub setup: Option<DescribedSetup>,
    /// The markers it came with outside its NC (`ProgramText::markers`).
    pub markers: Option<Arc<str>>,
}

/// `context` for reading a program that came with `markers` outside its NC.
fn with_markers(context: &ImportContext, markers: Option<&Arc<str>>) -> ImportContext {
    ImportContext { markers: markers.cloned(), ..context.clone() }
}

/// How a plan's programs come in: as operations of a new setup, or as a Fusion setup sent with
/// Send to OpenSpindle. Only a sent setup goes to a setup that is there already: the one made of
/// it (`Setup`).
#[derive(Debug, Clone, PartialEq)]
pub enum ImportTarget {
    NewSetup {
        /// What the new setup for the programs starts as: set up as where they came from
        /// describes it, as an Autodesk Fusion program's setup is; None for a setup set up as the
        /// first program describes (`described_setup`).
        new_setup: Option<Box<Setup>>,
        /// Whether a tool number the programs do not describe takes the library tool with that
        /// post-processor number, as for programs from your own CAM setup. Fusion's numbers do
        /// not identify cutters in the library; the tools a program describes fit either way.
        numbered_tools: bool,
    },
    /// A Fusion setup sent with Send to OpenSpindle: split by toolpath, which is not asked, into
    /// the setup made of it before (`setup_id`), whose operations of it are updated, or into a
    /// new setup (`new_setup`, set up as the program describes).
    Setup {
        setup_id: Option<String>,
        new_setup: Option<Box<Setup>>,
        /// How the setup's operations of the setup had their issues resolved: alike again.
        resolutions: Resolutions,
    },
}

/// Programs as dropped ones come in: into a new setup, taking library tools.
pub const NEW_SETUP: ImportTarget = ImportTarget::NewSetup { new_setup: None, numbered_tools: true };

/// Files read for importing: programs, with what importing asks about each; setups exported
/// with their setup, which come in whole; and files that cannot be used, which are reported.
#[derive(Debug, Clone)]
pub struct ImportPlan {
    pub programs: Vec<PlannedProgram>,
    pub setups: Vec<Setup>,
    pub problems: Vec<FileProblem>,
    pub target: ImportTarget,
}

/// A program's text to import, the name of the file it came as, where it came from, and the
/// markers it came with outside its NC.
#[derive(Debug, Clone, PartialEq)]
pub struct ProgramText {
    pub file_name: String,
    pub text: String,
    pub origin: Option<ProgramOrigin>,
    /// OpenSpindle's markers that came with it beside its NC (those of the sidecar OpenSpindle's
    /// Autodesk Fusion post writes), read as if they ended its NC; None for most.
    pub markers: Option<Arc<str>>,
}

/// How a program is imported: each issue resolved as chosen, by rule.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProgramAnswer {
    pub resolutions: Resolutions,
}

/// A program imported as it is: whole, with nothing changed.
pub static AS_IS: LazyLock<ProgramAnswer> = LazyLock::new(ProgramAnswer::default);

/// Whether importing has something to ask about a program: an issue.
pub fn asks_about(program: &PlannedProgram) -> bool {
    !program.issues.is_empty()
}

/// What the machine's rules the project reports find in a program, from its start, that they can
/// change.
fn planned_issues(
    text: &str,
    kit: &MachineDefinition,
    settings: &RuleSettings,
    start: &ProgramStart,
) -> Vec<ProgramFinding> {
    let rules = rules_of::<ProgramStage>(Some(kit));
    let subject = program_subject(text, Some(start.clone()));
    let run = RuleRun { settings: Some(settings), ..RuleRun::default() };
    run_rules(&rules, [&subject], &run)
        .iter()
        .map(|failure| failure.finding())
        .filter(|finding| !finding.fixes.is_empty())
        .collect()
}

/// Plans importing programs, read by `reader`, into a setup of `kit`'s machine, whose program rules the project's
/// settings report (`settings`), as `target` says: into a new setup (`NEW_PLATE` for dropped
/// files), or as the update of an operation. Each program starts
/// with what the ones before it leave set, in their order. An update resolves what was resolved
/// before alike, so it asks only about issues that are new.
pub fn plan_programs(
    reader: &dyn ProgramReader,
    texts: Vec<ProgramText>,
    context: &ImportContext,
    kit: &MachineDefinition,
    settings: &RuleSettings,
    target: ImportTarget,
) -> ImportPlan {
    let mut programs = Vec::new();
    let mut plates = Vec::new();
    let mut problems = Vec::new();
    let mut start = FRESH_START.clone();
    let empty = Resolutions::new();
    let resolved = match &target {
        ImportTarget::Setup { resolutions, .. } => resolutions,
        ImportTarget::NewSetup { .. } => &empty,
    };
    for ProgramText { file_name, text, origin, markers } in texts {
        // A program that cannot be used as it is imports as nothing, and is said so.
        let plate = match reader.setup(&file_name, &text, &with_markers(context, markers.as_ref())) {
            Ok(plate) => plate,
            Err(message) => {
                problems.push(FileProblem { file_name, message });
                continue;
            }
        };
        if reader.carries_setup(&text) {
            plates.push(plate);
            continue;
        }
        let issues = planned_issues(&text, kit, settings, &start)
            .into_iter()
            .filter(|planned| !resolved.contains_key(planned.rule))
            .collect();
        let split = split_parts(&text, kit);
        let next = program_end(&program_lines(&text), &start);
        let setup = reader.described_setup(&file_name, &text, markers.as_deref());
        programs.push(PlannedProgram { file_name, text, origin, start, issues, split, setup, markers });
        start = next;
    }
    ImportPlan { programs, setups: plates, problems, target }
}

/// A new setup for a plan's programs, set up as the first describes (`ProgramReader::setup`): with the
/// setup kept of the empty setup it replaces, else the stock its CAM's markers describe, else
/// none. None for a plan without programs, or a first program that cannot be used.
pub fn described_setup(
    reader: &dyn ProgramReader,
    plan: &ImportPlan,
    context: &ImportContext,
) -> Option<Setup> {
    let program = plan.programs.first()?;
    let context = with_markers(context, program.markers.as_ref());
    let plate = reader.setup(&program.file_name, &program.text, &context).ok()?;
    Some(Setup { operations: Vec::new(), tools: Vec::new(), ..plate })
}

/// What a program is called, as a setup's name: its Fusion setup's name, else its file's
/// name without the extension. Empty when nothing printable remains.
pub fn program_name(program: &PlannedProgram) -> String {
    match &program.origin {
        Some(origin) => normalize_text(&origin.program_name),
        None => normalize_text(stem(&program.file_name)),
    }
}

/// An NC file operation that keeps where its NC came from; any other operation as it is.
fn with_origin(mut item: TransferableOperation, origin: Option<&NcOrigin>) -> TransferableOperation {
    if let (Some(origin), OperationSource::File(source)) = (origin, &mut item.operation.source) {
        source.origin = Some(origin.clone());
    }
    item
}

/// The operations a program becomes, as answered: its issues resolved, then one operation, or
/// one per part it splits into, named after the part. A program that came from
/// somewhere it can be updated from gives each operation its origin: the program, its part and
/// how its issues were resolved.
pub fn planned_operations(
    reader: &dyn ProgramReader,
    program: &PlannedProgram,
    answer: &ProgramAnswer,
    context: &ImportContext,
    kit: &MachineDefinition,
) -> Result<Vec<TransferableOperation>, String> {
    let text = resolve_program(&program.text, kit, &answer.resolutions, &program.start);
    let parts = program.split.as_slice();
    let marked = with_markers(context, program.markers.as_ref());
    let parted;
    let context = if parts.is_empty() {
        &marked
    } else {
        parted = ImportContext {
            described_tools: Some(Arc::new(program_tools(&text, kit.cam_markers.as_ref()))),
            ..marked.clone()
        };
        &parted
    };
    let programs: Vec<(String, String, Option<NcOriginPart>, Option<usize>)> = if parts.is_empty() {
        vec![(program.file_name.clone(), text, None, None)]
    } else {
        split_program(&text, parts)
            .into_iter()
            .zip(parts)
            .enumerate()
            .map(|(index, (nc, part))| {
                (part.name.clone(), nc, Some(NcOriginPart { name: part.name.clone() }), Some(index))
            })
            .collect()
    };
    let mut operations = Vec::new();
    for (name, nc, part, index) in programs {
        let plate = reader.setup(&name, &nc, context)?;
        let is_part = part.is_some();
        let origin = program.origin.as_ref().map(|origin| {
            let feeds = origin.feeds(parts, index);
            origin.with(part, answer.resolutions.clone(), feeds)
        });
        let items = transferable(&plate).into_iter().map(|mut item| {
            // A part keeps its own name, which tells parts of one name apart.
            if is_part {
                item.operation.name.clone_from(&name);
            }
            with_origin(item, origin.as_ref())
        });
        operations.extend(items);
    }
    Ok(operations)
}

/// How each imported program is imported, in the order of the plan's programs.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ImportAnswers {
    pub programs: Vec<ProgramAnswer>,
}

/// Whether a plan has something to ask (`asks_about` one of its programs), which the import
/// questionnaire asks before `apply_import`; else it imports at once with `as_is_answers`.
pub fn needs_answers(plan: &ImportPlan) -> bool {
    plan.programs.iter().any(asks_about)
}

/// The answers a plan imports with when there is nothing to ask: each program as it is.
pub fn as_is_answers(plan: &ImportPlan) -> ImportAnswers {
    ImportAnswers { programs: plan.programs.iter().map(|_| AS_IS.clone()).collect() }
}
