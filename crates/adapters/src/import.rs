//! Importing NC and Fusion files into setups, on the domain's import workflow (`openspindle_domain::import`), the formats reading the files. Files are read and planned against the project as it
//! is: each program checked against its machine's design rules and split by toolpath. The
//! plan's questions are the import wizard's: the issues each program is the first to have.
//! Applying it builds the domain's one batch against the project as it is then, with what to say.
//!
//! Where programs go is not asked. A setup sent from Autodesk Fusion goes to the setup made of
//! it before (by its document's lineage id and the setup's id in it), updating its operations of
//! it there; files go to a new setup, which takes the place of the empty one a new project starts
//! with. No other setup changes.
//!
//! Question ids, and the option ids of each:
//! - `"program/{i}/issue/{rule}"`: what to do about an issue rule `rule` finds, asked once for
//!   every program it is alike in, `i` being the first; its resolutions (`ignore`, `drop`,
//!   `replace`). The answer goes to each of those programs; an issue unanswered is ignored.
//!
//! A send from Fusion is planned a setup at a time: a setup the add-in posts as several programs
//! (one per tool, as Fusion for Personal Use posts a setup that changes tools) is one plan into
//! one setup. Several plans are applied as one change.
//! Each plan `k`'s questions are its own, with `"{k}/"` before their ids.

use std::sync::Arc;

use openspindle_domain::design_rules::program_rules::{
    ProgramFinding, Resolution, finding_lines, suggestion,
};
use openspindle_domain::geometry::rotation::Frame3;
use openspindle_domain::import::apply::{self, ImportChange, ImportOutcome, with_program_setup_at};
use openspindle_domain::import::plan::{
    self as plan, ImportAnswers, ImportPlan as Plan, ImportTarget as Target, ProgramAnswer, Resolutions,
};
use openspindle_domain::models::composition::{MeshSource, Model, NodeId, OccurrenceSource, Relation};
use openspindle_domain::models::model::{ModelAsset, ModelRef, ProjectModel};
use openspindle_domain::primitives::{capitalize, plural};
use openspindle_domain::rules::rules::rule_by_id;
use openspindle_domain::setup::part::ProgramPart;
use openspindle_domain::setup::setup::notice;
use openspindle_domain::workspace::workspace::{WorkspaceCommand, WorkspaceState};
use openspindle_formats::import::files::{ProgramFile, plan_import};
use openspindle_formats::import::fusion::markers::{has_stock_markers, marker_lines};
use openspindle_formats::import::fusion::{FusionProgram as Posted, fusion_send_setup, plan_fusion_send};
use openspindle_formats::import::reader::Reader;
use openspindle_formats::models::glb::{asset_of, model_id};
use openspindle_formats::setup_envelope::carries_setup;
use openspindle_nc::program_lines::lines_text;
use openspindle_ports::host::{
    ImportAnswer, ImportApplied, ImportFile, ImportOption, ImportPlan, ImportQuestion, ImportQuestionId,
    ImportStep, ImportTarget, ImportToken,
};
use openspindle_ports::{BoxFuture, Edit, HostError, ImportPlanner, SetupId, WorkspaceDoc};

use crate::import_placement::ImportSetup;
use crate::workspace::{domain_doc, now_ms};

/// The setup answer for a new setup: no setup has an empty id.

#[derive(Debug, Default)]
pub struct DomainImport {
    /// The packaged catalogs' tools (`ImportPlanner::set_catalog`), as the domain has them.
    catalog: std::sync::Mutex<Arc<Vec<openspindle_domain::tools::tool::Tool>>>,
}

/// What a plan keeps to be applied: the import's plans (one, or one for each setup of a send of
/// several), each with the part its Fusion setup models, and the models they were read with.
struct Planned {
    plans: Vec<Plan>,
    fusion: Vec<FromFusion>,
    setting: ImportSetup,
}

/// What a plan's posted Fusion program brings besides its NC: the part its setup models, and, for
/// a program posted without OpenSpindle's markers, what to tell the user.
#[derive(Default)]
struct FromFusion {
    part: Option<(ProgramPart, Vec<ProjectModel>)>,
    unmarked: Option<String>,
    /// Why its setup's part could not be kept.
    unread: Option<String>,
}

impl FromFusion {
    /// What `file` brings, when Fusion posted it.
    fn of(file: &ImportFile) -> Self {
        let unmarked =
            file.fusion.as_ref().filter(|_| !marked(&file.bytes, file.sidecar.as_deref())).map(|program| {
                format!(
                    "{} has no OpenSpindle markers, so its stock, work origin and fixtures were not read. \
                 In Autodesk Fusion, choose OpenSpindle as its NC program's cascading post, then update it.",
                    program.name
                )
            });
        match part_of(file) {
            Ok(part) => Self { part, unmarked, unread: None },
            Err(error) => {
                let name = file.fusion.as_ref().map_or(file.name.as_str(), |program| program.name.as_str());
                Self {
                    part: None,
                    unmarked,
                    unread: Some(format!("{name}'s part could not be kept: {error}")),
                }
            }
        }
    }

    /// What the first posted program of `files` brings.
    fn first(files: &[ImportFile]) -> Self {
        files.iter().find(|file| file.fusion.is_some()).map(Self::of).unwrap_or_default()
    }
}

/// Whether a program tells its setup: the stock OpenSpindle's markers describe, in its NC or its
/// sidecar (`has_stock_markers`), or an exported setup's assembly in its envelope.
fn marked(nc: &[u8], sidecar: Option<&str>) -> bool {
    let text = String::from_utf8_lossy(nc);
    carries_setup(&text) || has_stock_markers(&marker_lines(&text, sidecar))
}

/// The plan, a setup it starts noting that its program came without OpenSpindle's markers.
fn noted(mut plan: Plan, from: &FromFusion) -> Plan {
    if let (Some(message), Target::NewSetup { new_setup: Some(plate), .. }) =
        (&from.unmarked, &mut plan.target)
    {
        plate.notices.push(notice(message, now_ms()));
    }
    plan
}

/// The part a posted Fusion program's setup models, for the setup it goes to (or updates), and
/// the meshes its model draws, which become the project's: its model the setup's design as a
/// tree, in the design's coordinates, named after its document and of it (`fusion_document`),
/// each node drawing its mesh as one of the project's (measured as the Models library measures a
/// model, `asset_of`); placed where the setup's work coordinates have the design. Its model's id
/// is the SHA-256 of its meshes' ids by their paths: the same meshes, the same part, whichever
/// setup of the design it came with. Why not, where a mesh cannot be kept.
fn part_of(file: &ImportFile) -> Result<Option<(ProgramPart, Vec<ProjectModel>)>, String> {
    let (Some(program), Some(model)) = (file.fusion.as_ref(), file.model.as_ref()) else { return Ok(None) };
    // The design's frame in the work coordinates.
    let at = model.wcs.inverse();
    let added_at = now_ms() as i64;
    let mut root = model.root.clone();
    let (mut meshes, mut key) = (Vec::with_capacity(model.meshes.len()), String::new());
    for (path, glb) in &model.meshes {
        let node =
            root.at_mut(path).ok_or_else(|| format!("{}'s part has a mesh of no model.", program.name))?;
        // The part is what is machined: nothing collides with its bodies.
        let asset = ModelAsset { collision_boxes: Vec::new(), ..asset_of(&node.name, glb, added_at)? };
        key.push_str(&format!("{path}\n{}\n", asset.id));
        node.mesh = Some(MeshSource {
            source: ModelRef::Project { id: asset.id.clone() },
            frame: Frame3::IDENTITY,
            bounding_box: asset.bounding_box,
            collision_boxes: Vec::new(),
            geometry: None,
        });
        meshes.push(ProjectModel { asset, glb: glb.clone() });
    }
    let id = model_id(key.as_bytes());
    root.id = NodeId::new(&id);
    root.name = program.document_name.clone();
    let model = Model {
        id,
        name: program.document_name.clone(),
        categories: Default::default(),
        root,
        materials: Vec::new(),
        appearance: None,
        physical_material: None,
        fusion_document: program.document_id.clone(),
        definition: None,
    };
    Ok(Some((ProgramPart { model, at }, meshes)))
}

impl Planned {
    /// Whether it is several plans, each asked about under its own prefix.
    fn several(&self) -> bool {
        self.plans.len() > 1
    }
}

/// The project a doc holds, or why it cannot take imports.
/// Why an import refuses a setup on a machine no machine definition has.
fn no_definition() -> HostError {
    HostError::Refused(openspindle_domain::machines::catalog::NO_DEFINITION.to_owned())
}

/// The machine imported programs are read for (`context::import_definition`).
fn import_definition(
    state: &WorkspaceState,
    context: &openspindle_domain::import::context::ImportContext,
) -> Result<&'static openspindle_domain::machines::definition::MachineDefinition, HostError> {
    openspindle_domain::import::context::import_definition(state, context).ok_or_else(no_definition)
}

fn state_of(doc: &WorkspaceDoc) -> Result<Arc<WorkspaceState>, HostError> {
    domain_doc(doc)
        .map(|doc| doc.state.clone())
        .ok_or_else(|| HostError::Refused("This project cannot take imports.".to_owned()))
}

/// A resolution as the questions name it: "ignore", "drop", "replace".
fn resolution_id(resolution: Resolution) -> String {
    serde_json::to_value(resolution)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_default()
}

fn resolution_of(id: &str) -> Option<Resolution> {
    serde_json::from_value(serde_json::Value::String(id.to_owned())).ok()
}

/// An issue alike in one program or several, asked about once: its question's
/// id, the issue, and the programs it is in with its lines there.
struct IssueGroup<'a> {
    id: ImportQuestionId,
    issue: &'a ProgramFinding,
    programs: Vec<(usize, Vec<u64>)>,
}

/// Alike issues: the same rule, problem and changes.
fn alike(one: &ProgramFinding, other: &ProgramFinding) -> bool {
    one.rule == other.rule
        && one.text.problem == other.text.problem
        && one.fixes.len() == other.fixes.len()
        && one
            .fixes
            .iter()
            .zip(&other.fixes)
            .all(|(one, other)| one.resolution == other.resolution && one.label == other.label)
}

/// The plan's issues, alike ones together, in the order the programs first have them.
fn issue_groups(plan: &Plan) -> Vec<IssueGroup<'_>> {
    let mut groups: Vec<IssueGroup<'_>> = Vec::new();
    for (index, program) in plan.programs.iter().enumerate() {
        for planned in &program.issues {
            let lines = finding_lines(planned);
            match groups.iter_mut().find(|group| alike(group.issue, planned)) {
                Some(group) => group.programs.push((index, lines)),
                None => groups.push(IssueGroup {
                    id: ImportQuestionId { plan: None, program: index, rule: planned.rule.to_owned() },
                    issue: planned,
                    programs: vec![(index, lines)],
                }),
            }
        }
    }
    groups
}

/// Keeping a program as it is, which every issue offers last.
const IGNORE: &str = "Ignore";
const IGNORE_DESCRIPTION: &str = "Keep the program as it is.";

fn option(id: &str, label: &str, description: Option<String>) -> ImportOption {
    ImportOption { id: id.to_owned(), label: label.to_owned(), description }
}

/// Where an issue is: its lines in one program, or the programs it is in.
fn issue_place(plan: &Plan, group: &IssueGroup<'_>) -> String {
    let Some(((first, lines), others)) = group.programs.split_first() else { return String::new() };
    let file_name = plan.programs.get(*first).map_or("", |program| program.file_name.as_str());
    if others.is_empty() {
        let lines: Vec<usize> = lines.iter().map(|line| *line as usize).collect();
        return format!("{} of {file_name}.", capitalize(&lines_text(&lines)));
    }
    format!("In {file_name} and {}.", plural(others.len(), "other program"))
}

fn issue_question(plan: &Plan, group: &IssueGroup<'_>) -> ImportQuestion {
    let issue = group.issue;
    // The changes its rule offers, the suggested one first, then keeping the program as it is.
    let mut options: Vec<ImportOption> = issue
        .fixes
        .iter()
        .map(|fix| {
            let resolution = resolution_id(Resolution::from(fix.resolution));
            option(&resolution, &fix.label, Some(fix.description.clone()))
        })
        .collect();
    options.push(option(&resolution_id(Resolution::Ignore), IGNORE, Some(IGNORE_DESCRIPTION.to_owned())));
    let default = options.first().map(|option| option.id.clone());
    ImportQuestion {
        id: group.id.clone(),
        label: rule_by_id(issue.rule).map_or_else(|| issue.rule.to_owned(), |rule| rule.label().to_owned()),
        options,
        default,
        problem: Some(format!("{} {}", issue.text.problem, issue_place(plan, group))),
        suggestion: Some(suggestion(issue).unwrap_or_else(|| IGNORE.to_owned())),
    }
}

/// What to ask: the issues in the order the programs first have them. Nothing, when the plan has
/// nothing to ask (`needs_answers`): it imports at once.
fn questions_of(plan: &Plan) -> Vec<ImportQuestion> {
    if !plan::needs_answers(plan) {
        return Vec::new();
    }
    issue_groups(plan).iter().map(|group| issue_question(plan, group)).collect()
}

/// The answers as the formats take them: what was not asked goes as it is.
fn answers_of(plan: &Plan, answers: &[ImportAnswer]) -> ImportAnswers {
    if answers.is_empty() {
        return plan::as_is_answers(plan);
    }
    let text = |id: &ImportQuestionId| {
        answers.iter().find(|answer| answer.question == *id).map(|answer| answer.option.as_str())
    };
    let groups = issue_groups(plan);
    let programs = plan
        .programs
        .iter()
        .map(|program| {
            let resolutions: Resolutions = program
                .issues
                .iter()
                .map(|planned| {
                    let group = groups.iter().find(|group| alike(group.issue, planned));
                    let answer = group.and_then(|group| text(&group.id)).and_then(resolution_of);
                    (planned.rule.to_owned(), answer.unwrap_or(Resolution::Ignore))
                })
                .collect();
            ProgramAnswer { resolutions }
        })
        .collect();
    ImportAnswers { programs }
}

/// What the plan does with each file: its programs, and the files it cannot use.
fn steps_of(plan: &Plan) -> Vec<ImportStep> {
    let programs = plan.programs.iter().map(|program| ImportStep {
        file: program.file_name.clone(),
        label: "An operation".to_owned(),
        setup: None,
        skipped: None,
    });
    let problems = plan.problems.iter().map(|problem| ImportStep {
        file: problem.file_name.clone(),
        label: String::new(),
        setup: None,
        skipped: Some(problem.message.clone()),
    });
    programs.chain(problems).collect()
}

/// A posted Fusion program, as the formats read it.
fn posted(file: &ImportFile) -> Result<Option<Posted>, HostError> {
    let Some(program) = &file.fusion else { return Ok(None) };
    let contents = std::str::from_utf8(&file.bytes)
        .map_err(|_| HostError::Refused(format!("{} is not valid UTF-8 text.", file.name)))?;
    Ok(Some(Posted {
        id: program.id.clone(),
        name: program.name.clone(),
        document_name: program.document_name.clone(),
        document_id: program.document_id.clone(),
        operation_id: program.operation_id,
        setup_id: program.setup_id,
        setup_name: program.setup_name.clone(),
        file_name: file.name.clone(),
        contents: contents.to_owned(),
        sidecar: file.sidecar.as_deref().map(str::to_owned),
        operations: program.operations.clone(),
    }))
}

/// The Fusion setup a posted file's program is of, as it groups programs: its document (lineage
/// id, else name) and the setup's id; None for a program without a setup id.
fn setup_key(file: &ImportFile) -> Option<(&str, i64)> {
    let program = file.fusion.as_ref()?;
    let document = program.document_id.as_deref().unwrap_or(&program.document_name);
    Some((document, program.setup_id?))
}

/// The posted files, by the Fusion setup they are of, each setup where its first program is and
/// its programs in their order (the order Fusion lists them); a program without a setup alone.
fn by_setup(files: &[ImportFile]) -> Vec<Vec<&ImportFile>> {
    let mut groups: Vec<Vec<&ImportFile>> = Vec::new();
    for file in files.iter().filter(|file| file.fusion.is_some()) {
        let setup = setup_key(file);
        let same = |group: &&mut Vec<&ImportFile>| {
            setup.is_some() && group.first().is_some_and(|first| setup_key(first) == setup)
        };
        match groups.iter_mut().find(same) {
            Some(group) => group.push(file),
            None => groups.push(vec![file]),
        }
    }
    groups
}

/// The import's plans for `files` into `target`, each with what its Fusion program brings: one,
/// or for the setups of one send one each (then plain files with them make one more).
fn plan_files(
    state: &WorkspaceState,
    setting: &ImportSetup,
    files: &[ImportFile],
    target: &ImportTarget,
) -> Result<Vec<(Plan, FromFusion)>, HostError> {
    let posted_files = files.iter().filter(|file| file.fusion.is_some()).count();
    let plain = || -> Result<Option<(Plan, FromFusion)>, HostError> {
        let plain: Vec<ImportFile> = files.iter().filter(|file| file.fusion.is_none()).cloned().collect();
        if plain.is_empty() {
            return Ok(None);
        }
        Ok(Some((plan_one(state, setting, &plain, target)?, FromFusion::default())))
    };
    match target {
        // The setups of one send: a plan each, of all the programs of the setup (`by_setup`; one
        // per tool for a setup Fusion posts so), its part from the first.
        ImportTarget::FusionSetup if posted_files > 1 => {
            let mut plans = Vec::new();
            for setup in by_setup(files) {
                let Some(first) = setup.first() else { continue };
                let from = FromFusion::of(first);
                let posted: Vec<Posted> =
                    setup.iter().filter_map(|file| posted(file).transpose()).collect::<Result<_, _>>()?;
                plans.push((noted(plan_send(state, setting, &posted)?, &from), from));
            }
            plans.extend(plain()?);
            Ok(plans)
        }
        _ => {
            let from = FromFusion::first(files);
            Ok(vec![(noted(plan_one(state, setting, files, target)?, &from), from)])
        }
    }
}

/// The import's plan for a Fusion setup sent with Send to OpenSpindle, as its posted programs (one,
/// or one per tool in its order): into the setup it was sent to before, else a new one.
fn plan_send(state: &WorkspaceState, setting: &ImportSetup, programs: &[Posted]) -> Result<Plan, HostError> {
    let Some(first) = programs.first() else {
        return Err(HostError::Refused("Send the Fusion setup from Autodesk Fusion again.".to_owned()));
    };
    let context = setting.context(state)?;
    let plate = fusion_send_setup(first, state);
    let kit = match plate {
        Some(plate) => {
            openspindle_domain::machines::catalog::definition_for_setup(plate).ok_or_else(no_definition)?
        }
        None => import_definition(state, &context)?,
    };
    plan_fusion_send(programs, plate, &context, kit, &state.rule_settings).map_err(HostError::Refused)
}

/// The import's plan for `files` into `target`, one operation at most.
fn plan_one(
    state: &WorkspaceState,
    setting: &ImportSetup,
    files: &[ImportFile],
    target: &ImportTarget,
) -> Result<Plan, HostError> {
    let context = setting.context(state)?;
    let settings = &state.rule_settings;
    let fusion = files.iter().find_map(|file| posted(file).transpose()).transpose()?;
    match (target, fusion) {
        // A program from Fusion comes with its send.
        (ImportTarget::Setups, Some(_)) => {
            Err(HostError::Refused("Send the Fusion setup from Autodesk Fusion again.".to_owned()))
        }
        (ImportTarget::Setups, None) => {
            let read: Vec<ProgramFile> = files
                .iter()
                .map(|file| ProgramFile {
                    name: file.name.clone(),
                    bytes: file.bytes.to_vec(),
                    sidecar: file.sidecar.clone(),
                })
                .collect();
            Ok(plan_import(&read, &context, import_definition(state, &context)?, settings))
        }
        // A sent Fusion setup: into the setup it was sent to before, else a new one.
        (ImportTarget::FusionSetup, Some(program)) => {
            plan_send(state, setting, std::slice::from_ref(&program))
        }
        (ImportTarget::FusionSetup, None) => {
            Err(HostError::Refused("Send the Fusion setup from Autodesk Fusion again.".to_owned()))
        }
    }
}

/// The questions of `planned`: its plan's, or each plan's as that plan's (`ImportQuestionId::plan`).
fn planned_questions(planned: &Planned) -> Vec<ImportQuestion> {
    if !planned.several() {
        return planned.plans.iter().flat_map(questions_of).collect();
    }
    let mut questions = Vec::new();
    for (k, plan) in planned.plans.iter().enumerate() {
        let asked = questions_of(plan).into_iter();
        questions.extend(asked.map(|question| ImportQuestion {
            id: ImportQuestionId { plan: Some(k), ..question.id.clone() },
            ..question
        }));
    }
    questions
}

/// `change` with the program's part going to the setup its operations went to, in the same
/// change: also when the update leaves the NC as it was but the part is new, and when the change
/// is a single command.
fn with_part(
    change: &mut ImportChange,
    (part, meshes): (ProgramPart, Vec<ProjectModel>),
    state: &WorkspaceState,
) {
    let Some(plate_id) = change.select.clone() else { return };
    let plate = state.setups.iter().find(|plate| plate.id == plate_id);
    // New where the setup's part is not this model, placed where its program has the design.
    let new = !plate.and_then(|plate| plate.assembly.part_occurrence()).is_some_and(|held| {
        held.model == OccurrenceSource::Model { id: part.model.id.clone() }
            && matches!(&held.relation, Some(Relation::Joint { offset, .. }) if *offset == part.at)
    });
    // The project's meshes are given again only where the project lacks them.
    let meshes = meshes.into_iter().filter(|mesh| !state.models.contains_key(&mesh.asset.id)).collect();
    let command = WorkspaceCommand::SetupPart { setup_id: plate_id.clone(), part: Some(part), meshes };
    let pending = change.setup.as_mut().filter(|pending| pending.setup_id == plate_id);
    change.command = match (change.command.take(), pending) {
        // Before the setup is set up from its program's Fusion setup, which can then put the
        // work origin on the part.
        (batch, Some(pending)) => {
            let mut commands = match batch {
                Some(WorkspaceCommand::Batch { commands }) => commands,
                Some(other) => vec![other],
                None => Vec::new(),
            };
            let at = pending.at.min(commands.len());
            commands.insert(at, command);
            pending.at = at + 1;
            Some(WorkspaceCommand::Batch { commands })
        }
        (Some(WorkspaceCommand::Batch { mut commands }), None) => {
            commands.push(command);
            Some(WorkspaceCommand::Batch { commands })
        }
        (Some(other), None) => Some(WorkspaceCommand::Batch { commands: vec![other, command] }),
        (None, None) if new => Some(WorkspaceCommand::Batch { commands: vec![command] }),
        (None, None) => None,
    };
}

/// What applying `planned` with `answers` does to the project as it is (`state`): each plan's
/// batch, together one change. Of several, one that cannot be applied is said with the problems.
fn applied(
    planned: &Planned,
    answers: &[ImportAnswer],
    state: &WorkspaceState,
    catalog: &[openspindle_domain::tools::tool::Tool],
) -> Result<ImportApplied, HostError> {
    let setting = &planned.setting;
    let context = setting.context(state)?;
    let several = planned.several();
    let mut out = ImportApplied::default();
    let (mut successes, mut updates, mut problems) = (Vec::new(), Vec::new(), Vec::new());
    // Programs imported into new setups, and those setups.
    let (mut imported, mut new_plates) = (0, 0);
    for (k, plan) in planned.plans.iter().enumerate() {
        let answers = match several {
            false => answers_of(plan, answers),
            true => {
                let own: Vec<ImportAnswer> = answers
                    .iter()
                    .filter(|answer| answer.question.plan == Some(k))
                    .map(|answer| ImportAnswer {
                        question: ImportQuestionId { plan: None, ..answer.question.clone() },
                        option: answer.option.clone(),
                    })
                    .collect();
                answers_of(plan, &own)
            }
        };
        let mut change = match apply::apply_import(&Reader, plan, &answers, state, &context) {
            Ok(change) => change,
            Err(error) if several => {
                problems.push(error);
                continue;
            }
            Err(error) => return Err(HostError::Refused(error)),
        };
        // The tools its operations bind that the project lacks come along: catalog tools, and
        // those the program describes that no tool fits.
        if let Some(command) = change.command.take() {
            let tools = apply::tools_to_add(&command, plan, state, catalog);
            if !tools.is_empty()
                && let Some(pending) = change.setup.as_mut()
            {
                pending.at += 1;
            }
            change.command = Some(match (tools.is_empty(), command) {
                (true, command) => command,
                (false, WorkspaceCommand::Batch { mut commands }) => {
                    commands.insert(0, WorkspaceCommand::ToolsAdd { tools });
                    WorkspaceCommand::Batch { commands }
                }
                (false, command) => {
                    WorkspaceCommand::Batch { commands: vec![WorkspaceCommand::ToolsAdd { tools }, command] }
                }
            });
        }
        let from = planned.fusion.get(k);
        if let Some(part) = from.and_then(|from| from.part.clone()) {
            with_part(&mut change, part, state);
        }
        // The setup set up from its program, against the project as the batch so far leaves it.
        if let Some(pending) = change.setup.take() {
            change.command = with_program_setup_at(state, change.command.take(), &pending, context.now)
                .map_err(HostError::Refused)?;
        }
        problems.extend(from.and_then(|from| from.unmarked.clone()));
        problems.extend(from.and_then(|from| from.unread.clone()));
        if let Some(command) = &change.command {
            out.edits.push(Edit::Command(Box::new(command.clone())));
            if matches!(plan.target, Target::NewSetup { .. }) {
                imported += plan.programs.len();
                new_plates += 1;
            }
        }
        out.select = out.select.or(change.select.map(SetupId));
        // Of several programs, one imported before says how it updated its setup.
        match (several, &plan.target) {
            (true, Target::Setup { .. }) => updates.extend(change.outcome),
            _ => successes.extend(change.outcome),
        }
        problems.extend(change.problems);
    }
    out.success = match several {
        false => (!successes.is_empty()).then(|| said(&successes)),
        true => {
            let new = match (imported, new_plates) {
                (0, _) => None,
                (programs, plates) if programs == plates => {
                    Some(format!("Imported {} into new setups.", plural(programs, "program")))
                }
                (programs, plates) => Some(format!(
                    "Imported {} into {}.",
                    plural(programs, "program"),
                    plural(plates, "new setup")
                )),
            };
            let said: Vec<String> = new.into_iter().chain(updates.iter().map(ToString::to_string)).collect();
            (!said.is_empty()).then(|| said.join(" "))
        }
    };
    let mut seen = std::collections::HashSet::new();
    problems.retain(|problem| seen.insert(problem.clone()));
    out.problems = (!problems.is_empty()).then(|| problems.join(" "));
    if out.edits.is_empty()
        && let Some(problems) = &out.problems
        && several
    {
        return Err(HostError::Refused(problems.clone()));
    }
    Ok(out)
}

/// What `outcomes` did, one sentence each.
fn said(outcomes: &[ImportOutcome]) -> String {
    outcomes.iter().map(ToString::to_string).collect::<Vec<_>>().join(" ")
}

/// The project as an import plans against it: its library, then the catalogs' tools it does not
/// have, which a program's tools may fit too; the project's win where both fit alike.
fn with_catalog(
    state: Arc<WorkspaceState>,
    catalog: &[openspindle_domain::tools::tool::Tool],
) -> Arc<WorkspaceState> {
    if catalog.is_empty() {
        return state;
    }
    let mut tools = (*state.tools).clone();
    tools.extend(catalog.iter().filter(|tool| !state.tools.iter().any(|own| own.id == tool.id)).cloned());
    Arc::new(WorkspaceState { tools: Arc::new(tools), ..(*state).clone() })
}

impl ImportPlanner for DomainImport {
    fn set_catalog(&self, tools: Vec<openspindle_ports::Tool>) {
        let tools = tools
            .iter()
            .filter_map(|tool| {
                serde_json::to_value(tool).ok().and_then(|json| serde_json::from_value(json).ok())
            })
            .collect();
        *self.catalog.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Arc::new(tools);
    }

    fn plan(
        &self,
        doc: WorkspaceDoc,
        models: Vec<Model>,
        files: Vec<ImportFile>,
        target: ImportTarget,
    ) -> BoxFuture<'_, Result<ImportPlan, HostError>> {
        let catalog = Arc::clone(&self.catalog.lock().unwrap_or_else(|poisoned| poisoned.into_inner()));
        Box::pin(async move {
            let state = with_catalog(state_of(&doc)?, &catalog);
            // Reading and checking programs is the import's big work: off the runtime's threads.
            let planned = tokio::task::spawn_blocking(move || {
                let setting = ImportSetup::of(models);
                let (plans, fusion) = plan_files(&state, &setting, &files, &target)?.into_iter().unzip();
                let planned = Planned { plans, fusion, setting };
                let questions = planned_questions(&planned);
                let steps = planned.plans.iter().flat_map(steps_of).collect();
                Ok::<_, HostError>((planned, questions, steps))
            })
            .await
            .map_err(|error| HostError::Format(format!("The import failed unexpectedly: {error}")))?;
            let (planned, questions, steps) = planned?;
            Ok(ImportPlan { steps, questions, token: Some(ImportToken(Arc::new(planned))) })
        })
    }

    fn apply(
        &self,
        doc: &WorkspaceDoc,
        plan: &ImportPlan,
        answers: &[ImportAnswer],
    ) -> Result<ImportApplied, HostError> {
        let planned = plan
            .token
            .as_ref()
            .and_then(|token| token.0.downcast_ref::<Planned>())
            .ok_or_else(|| HostError::Refused("Plan the import again.".to_owned()))?;
        let catalog = Arc::clone(&self.catalog.lock().unwrap_or_else(|poisoned| poisoned.into_inner()));
        applied(planned, answers, &*state_of(doc)?, &catalog)
    }
}
