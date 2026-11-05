//! The domain's stages of checking: each stage's subject, the fixes its rules offer
//! and what its failures add, on the one generic runner (`openspindle_machine_contract::rules`).
//!
//! A stage's rule list is, as the contract's `command_rules`
//! is, a function `foo_rules()` returning `Vec<StageRule<FooStage>>`: the stages whose subjects
//! borrow a setup or a machine carry that borrow's lifetime, so their rules are made for it.

use openspindle_reasons::Reason;
use std::convert::Infallible;
use std::marker::PhantomData;
use std::sync::Arc;

use openspindle_machine_contract::anchors::AnchorConfiguration;
use openspindle_machine_contract::command_rules::{CommandRule, CommandStage};
use openspindle_rules::{Rule, RuleLimit, RuleResult, RuleSettings, RuleSeverity, RuleStage};
use serde::{Deserialize, Serialize};

use crate::compile::compile::CompiledSetup;
use crate::compile::generation::Unplannable;
use crate::design_rules::program_rules::{FRESH_START, ProgramStart};
use crate::diagnosis::evidence::MachineEvidence;
use crate::diagnosis::resolution::Resolution;
use crate::diagnostics::{Place, QuickFix, RuleFixResolution, Subject};
use crate::machines::definition::MachineDefinition;
use crate::operations::operation::Operation;
use crate::probing::tasks::grid::analysis::{GridSize, HeightOutlier, SurfaceFit};
use crate::setup::setup::{Setup, SetupNotice, SetupTool};
use crate::tools::tool::Tool;
use crate::tools::tool_numbers::KeptNumber;
use openspindle_nc::gcode::GCodeSegment;
use openspindle_nc::program_lines::{ProgramLines, program_lines};

/// What a failure is about, and where on the bed, for views that list it as a diagnostic.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DiagnosticDetails {
    pub about: Option<Subject>,
    pub places: Option<Vec<Place>>,
    /// Why, typed, where the views word it (a probing operation's parameter); without it, the
    /// problem says why.
    pub reason: Option<Reason>,
}

/// NC as written, with what runs before it: an operation's own NC, a program to import, a console line.
#[derive(Debug, Clone)]
pub struct ProgramSubject {
    pub program: ProgramLines,
    pub start: ProgramStart,
}

/// A change a program rule makes to a program; lines keep their numbers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProgramFix {
    pub resolution: RuleFixResolution,
    pub label: String,
    pub description: String,
}

/// One move of a setup's compiled program that reaches below the stock top over its footprint (without stock, below Z0 over the cuts), as the design rule check walks them.
#[derive(Debug, Clone)]
pub struct MoveSubject {
    pub segment: GCodeSegment,
    /// The operation whose lines it is on; None for the program's own lines.
    pub operation_id: Option<String>,
    /// A feed move that cuts: not rapid, not the probe's (T0, the 3D probe's slot), and not
    /// straight down into what the moves before it cut.
    pub cutting: bool,
    pub descent: Descent,
    /// How far below the stock top (without stock, Z0) it reaches.
    pub depth: f64,
    /// How far below the stock bottom it reaches; None without stock.
    pub under: Option<f64>,
    /// The library tool the setup's tool table gives its tool; None where the table gives none.
    pub tool: Option<Arc<MoveTool>>,
}

/// A move of a setup's compiled program as the design rule check reaches it, before it tests it:
/// whether its tool has a diameter to test it with.
#[derive(Debug, Clone)]
pub struct ToolMoveSubject {
    /// Its line in the compiled program.
    pub line: usize,
    /// The operation whose lines it is on; None for the program's own lines.
    pub operation_id: Option<String>,
    pub diameter: bool,
}

/// Whether a move goes straight down: Z falls with no travel in X or Y.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Descent {
    /// It travels in X or Y, or Z does not fall: a cut, a ramp or a retract.
    None,
    /// Straight down where the moves before it cut at least as deep, at its axis.
    IntoCut,
    /// Straight down into the stock: a plunge.
    Plunge,
}

/// A move's tool as the tool length rules test it, its lengths in mm.
#[derive(Debug, Clone, PartialEq)]
pub struct MoveTool {
    /// Its tool table number; None for the program's tool.
    pub number: Option<i64>,
    pub name: String,
    pub flute_length: Option<f64>,
    /// Its shoulder length where it is longer than the flutes and the neck narrower than the
    /// cut, which the neck clears; None otherwise.
    pub neck_length: Option<f64>,
    /// How far it reaches below its holder.
    pub body_length: Option<f64>,
}

/// One entry of a setup's tool table, with the library tool it names (None where the library has
/// none) and what the setup's machine keeps its number for (None for a cutting tool's number).
#[derive(Debug, Clone, Copy)]
pub struct ToolRuleSubject<'a> {
    pub entry: &'a SetupTool,
    pub tool: Option<&'a Tool>,
    pub kept: Option<KeptNumber>,
}

/// One operation of a setup, with its machine's machine definition and the compiled program. It has no part:
/// what these rules read is the program's identity (`compile::inputs`).
#[derive(Clone, Copy)]
pub struct OperationRuleSubject<'a> {
    pub operation: &'a Operation,
    pub setup: &'a Setup,
    pub definition: &'a MachineDefinition,
    pub compiled: &'a CompiledSetup,
}

/// One operation of a setup, with the project's part its references may be on: what the
/// program's identity leaves out (`compile::inputs`).
#[derive(Clone, Copy)]
pub struct ReferenceRuleSubject<'a> {
    pub operation: &'a Operation,
    pub setup: &'a Setup,
}

/// Why a setup's NC, or one of its operations', is not generated, on the setup it is of.
#[derive(Clone, Copy)]
pub struct GenerationSubject<'a> {
    pub setup: &'a Setup,
    pub unplannable: &'a Unplannable,
}

/// A setup's assembly as a whole (the notice None), or one of its notices.
#[derive(Clone, Copy)]
pub struct SetupRuleSubject<'a> {
    pub setup: &'a Setup,
    pub notice: Option<&'a SetupNotice>,
}

/// The connected machine, as far as running a setup depends on it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectedMachine {
    pub connected_device_id: Option<String>,
    pub anchors: Option<AnchorConfiguration>,
    /// How far apart the lowest and highest points of the height map the machine applies are, mm;
    /// None while it applies none, or does not say.
    pub compensation: Option<f64>,
}

/// Before Run: the setup to run (None without one), or one of its operations, against the connected machine.
#[derive(Debug, Clone, Copy)]
pub struct RunRuleSubject<'a> {
    pub setup: Option<&'a Setup>,
    pub operation: Option<&'a Operation>,
    pub machine: &'a ConnectedMachine,
}

/// A height map read after probing, as its review measures it.
#[derive(Debug, Clone)]
pub struct HeightMapSubject {
    pub size: GridSize,
    pub expected: Option<GridSize>,
    pub total: usize,
    pub measured: usize,
    pub missing: usize,
    pub outliers: Vec<HeightOutlier>,
    /// None with too few heights to fit a plane.
    pub surface: Option<SurfaceFit>,
    /// The largest deviation from a plane still called flat, mm.
    pub tolerance: f64,
}

/// What a diagnosis finding adds: its title, where its rule's label does not name it, such as an
/// alarm by its code.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DiagnosisDetails {
    pub title: Option<String>,
}

/// The program rules' stage: NC as written, which they change by dropping or replacing lines.
pub struct ProgramStage;

impl RuleStage for ProgramStage {
    const NAME: &'static str = "program";
    type Subject = ProgramSubject;
    type Fix = ProgramFix;
    type Details = ();
}

/// The move rules' stage: a compiled program's moves, which they never fix.
pub struct MoveStage;

impl RuleStage for MoveStage {
    const NAME: &'static str = "move";
    type Subject = MoveSubject;
    type Fix = Infallible;
    type Details = ();
}

/// The tool length rules' stage: a compiled program's moves by the tool that makes them, which
/// they never fix.
pub struct ToolLengthStage;

impl RuleStage for ToolLengthStage {
    const NAME: &'static str = "tool-length";
    type Subject = MoveSubject;
    type Fix = Infallible;
    type Details = ();
}

/// The moves the design rule check reaches, before it tests them: whether it can, which it never
/// fixes.
pub struct ToolDiameterStage;

impl RuleStage for ToolDiameterStage {
    const NAME: &'static str = "tool-diameter";
    type Subject = ToolMoveSubject;
    type Fix = Infallible;
    type Details = ();
}

/// The tool rules' stage: a setup's tool table, listed as diagnostics.
pub struct ToolStage<'a>(PhantomData<&'a ()>);

impl<'a> RuleStage for ToolStage<'a> {
    const NAME: &'static str = "tool";
    type Subject = ToolRuleSubject<'a>;
    type Fix = QuickFix;
    type Details = DiagnosticDetails;
}

/// The operation rules' stage: a setup's operations, listed as diagnostics.
pub struct OperationStage<'a>(PhantomData<&'a ()>);

impl<'a> RuleStage for OperationStage<'a> {
    const NAME: &'static str = "operation";
    type Subject = OperationRuleSubject<'a>;
    type Fix = QuickFix;
    type Details = DiagnosticDetails;
}

/// The generation stage: why NC is not generated, listed as diagnostics.
pub struct GenerationStage<'a>(PhantomData<&'a ()>);

impl<'a> RuleStage for GenerationStage<'a> {
    const NAME: &'static str = "generation";
    type Subject = GenerationSubject<'a>;
    type Fix = QuickFix;
    type Details = DiagnosticDetails;
}

/// The reference rules' stage: a setup's operations, with where it places the project's part
/// and the part, listed as diagnostics apart from the program's.
pub struct ReferenceStage<'a>(PhantomData<&'a ()>);

impl<'a> RuleStage for ReferenceStage<'a> {
    const NAME: &'static str = "reference";
    type Subject = ReferenceRuleSubject<'a>;
    type Fix = QuickFix;
    type Details = DiagnosticDetails;
}

/// The setup rules' stage: a setup's assembly and its notices, listed as diagnostics.
pub struct SetupStage<'a>(PhantomData<&'a ()>);

impl<'a> RuleStage for SetupStage<'a> {
    const NAME: &'static str = "setup";
    type Subject = SetupRuleSubject<'a>;
    type Fix = QuickFix;
    type Details = DiagnosticDetails;
}

/// Run's rules' stage: a setup and its operations against the connected machine, listed as diagnostics.
pub struct RunStage<'a>(PhantomData<&'a ()>);

impl<'a> RuleStage for RunStage<'a> {
    const NAME: &'static str = "run";
    type Subject = RunRuleSubject<'a>;
    type Fix = QuickFix;
    type Details = DiagnosticDetails;
}

/// The height map review's stage, which never fixes.
pub struct HeightMapStage;

impl RuleStage for HeightMapStage {
    const NAME: &'static str = "height-map";
    type Subject = HeightMapSubject;
    type Fix = Infallible;
    type Details = ();
}

/// What is known about the connected machine. A failure is a finding, which its rule's label
/// names unless its `title` names it otherwise, such as an alarm by its code.
pub struct DiagnosisStage<'a>(PhantomData<&'a ()>);

impl<'a> RuleStage for DiagnosisStage<'a> {
    const NAME: &'static str = "diagnosis";
    type Subject = MachineEvidence<'a>;
    type Fix = Resolution;
    type Details = DiagnosisDetails;
}

/// A rule of a stage.
pub type StageRule<S> = Rule<S>;

/// A rule's failure in a run of a stage.
pub type StageFailure<'r, 's, S> = RuleResult<'r, 's, S>;

/// A rule of any stage: what the one list holds.
pub enum AnyRule<'a> {
    Command(CommandRule<'a>),
    Program(StageRule<ProgramStage>),
    Move(StageRule<MoveStage>),
    ToolLength(StageRule<ToolLengthStage>),
    ToolDiameter(StageRule<ToolDiameterStage>),
    Tool(StageRule<ToolStage<'a>>),
    Generation(StageRule<GenerationStage<'a>>),
    Operation(StageRule<OperationStage<'a>>),
    Reference(StageRule<ReferenceStage<'a>>),
    Setup(StageRule<SetupStage<'a>>),
    Run(StageRule<RunStage<'a>>),
    HeightMap(StageRule<HeightMapStage>),
    Diagnosis(StageRule<DiagnosisStage<'a>>),
}

/// What every rule says of itself, whatever its stage (its accessor `$field`).
macro_rules! any_rule_field {
    ($rule:expr, $field:ident) => {
        match $rule {
            AnyRule::Command(rule) => rule.$field(),
            AnyRule::Program(rule) => rule.$field(),
            AnyRule::Move(rule) => rule.$field(),
            AnyRule::ToolLength(rule) => rule.$field(),
            AnyRule::ToolDiameter(rule) => rule.$field(),
            AnyRule::Tool(rule) => rule.$field(),
            AnyRule::Generation(rule) => rule.$field(),
            AnyRule::Operation(rule) => rule.$field(),
            AnyRule::Reference(rule) => rule.$field(),
            AnyRule::Setup(rule) => rule.$field(),
            AnyRule::Run(rule) => rule.$field(),
            AnyRule::HeightMap(rule) => rule.$field(),
            AnyRule::Diagnosis(rule) => rule.$field(),
        }
    };
}

impl AnyRule<'_> {
    /// The stage it tests, as rules name it: "tool", "height-map".
    pub fn stage(&self) -> &'static str {
        match self {
            Self::Command(_) => CommandStage::NAME,
            Self::Program(_) => ProgramStage::NAME,
            Self::Move(_) => MoveStage::NAME,
            Self::ToolLength(_) => ToolLengthStage::NAME,
            Self::ToolDiameter(_) => ToolDiameterStage::NAME,
            Self::Tool(_) => ToolStage::NAME,
            Self::Generation(_) => GenerationStage::NAME,
            Self::Operation(_) => OperationStage::NAME,
            Self::Reference(_) => ReferenceStage::NAME,
            Self::Setup(_) => SetupStage::NAME,
            Self::Run(_) => RunStage::NAME,
            Self::HeightMap(_) => HeightMapStage::NAME,
            Self::Diagnosis(_) => DiagnosisStage::NAME,
        }
    }

    pub fn id(&self) -> &'static str {
        any_rule_field!(self, id)
    }

    pub fn label(&self) -> &'static str {
        any_rule_field!(self, label)
    }

    pub fn description(&self) -> &'static str {
        any_rule_field!(self, description)
    }

    pub fn severity(&self) -> RuleSeverity {
        any_rule_field!(self, severity)
    }

    pub fn configurable(&self) -> bool {
        any_rule_field!(self, is_configurable)
    }

    pub fn limit(&self) -> Option<RuleLimit> {
        any_rule_field!(self, rule_limit)
    }

    pub fn chain(&self) -> Option<&'static str> {
        any_rule_field!(self, rule_chain)
    }

    /// How a project reports the rule, and its limit (`Rule::setting`).
    pub fn setting(&self, settings: &RuleSettings) -> (RuleSeverity, f64) {
        match self {
            Self::Command(rule) => rule.setting(settings),
            Self::Program(rule) => rule.setting(settings),
            Self::Move(rule) => rule.setting(settings),
            Self::ToolLength(rule) => rule.setting(settings),
            Self::ToolDiameter(rule) => rule.setting(settings),
            Self::Tool(rule) => rule.setting(settings),
            Self::Generation(rule) => rule.setting(settings),
            Self::Operation(rule) => rule.setting(settings),
            Self::Reference(rule) => rule.setting(settings),
            Self::Setup(rule) => rule.setting(settings),
            Self::Run(rule) => rule.setting(settings),
            Self::HeightMap(rule) => rule.setting(settings),
            Self::Diagnosis(rule) => rule.setting(settings),
        }
    }
}

/// A stage of the one list: what picks its rules out of it (a stage name, as a type).
pub trait Stage<'a>: RuleStage + Sized {
    /// The rule, when it is one of this stage's.
    fn pick(rule: AnyRule<'a>) -> Option<StageRule<Self>>;
}

macro_rules! stage_of {
    ($stage:ty, $variant:ident) => {
        impl<'a> Stage<'a> for $stage {
            fn pick(rule: AnyRule<'a>) -> Option<StageRule<Self>> {
                match rule {
                    AnyRule::$variant(rule) => Some(rule),
                    _ => None,
                }
            }
        }
    };
}

stage_of!(CommandStage<'a>, Command);
stage_of!(ProgramStage, Program);
stage_of!(MoveStage, Move);
stage_of!(ToolLengthStage, ToolLength);
stage_of!(ToolDiameterStage, ToolDiameter);
stage_of!(ToolStage<'a>, Tool);
stage_of!(GenerationStage<'a>, Generation);
stage_of!(OperationStage<'a>, Operation);
stage_of!(ReferenceStage<'a>, Reference);
stage_of!(SetupStage<'a>, Setup);
stage_of!(RunStage<'a>, Run);
stage_of!(HeightMapStage, HeightMap);
stage_of!(DiagnosisStage<'a>, Diagnosis);

/// NC text as the program rules test it, from its start (a fresh start without one).
pub fn program_subject(text: &str, start: Option<ProgramStart>) -> ProgramSubject {
    ProgramSubject { program: program_lines(text), start: start.unwrap_or_else(|| FRESH_START.clone()) }
}

/// The subjects Run's rules test: the setup (or none), then each of its operations.
pub fn run_subjects<'a>(plate: Option<&'a Setup>, machine: &'a ConnectedMachine) -> Vec<RunRuleSubject<'a>> {
    let mut subjects = vec![RunRuleSubject { setup: plate, operation: None, machine }];
    if let Some(plate) = plate {
        subjects.extend(plate.operations.iter().map(|operation| RunRuleSubject {
            setup: Some(plate),
            operation: Some(operation),
            machine,
        }));
    }
    subjects
}

/// The subjects the setup rules test: the setup's assembly, then each of its notices.
pub fn setup_subjects(plate: &Setup) -> Vec<SetupRuleSubject<'_>> {
    let mut subjects = vec![SetupRuleSubject { setup: plate, notice: None }];
    subjects
        .extend(plate.notices.iter().map(|notice| SetupRuleSubject { setup: plate, notice: Some(notice) }));
    subjects
}
