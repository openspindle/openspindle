//! What a program rule finds in a program and what resolves it: issues and
//! their choices, what a program starts with, and the program with chosen resolutions made.

use openspindle_rules::{Finding, RuleRun, run_rules};
use serde::{Deserialize, Serialize};

use crate::diagnostics::RuleFixResolution;
use crate::machines::definition::MachineDefinition;
use crate::operations::operation::{FileSource, Operation, OperationSource};
use crate::rules::rules::rules_of;
use crate::rules::stages::{ProgramFix, ProgramStage, ProgramSubject};
use openspindle_nc::modal_state::{initial_modal_state, next_modal_state};
use openspindle_nc::program_lines::{ProgramLines, program_lines};

/// What is done about an issue: nothing, or a change its rule makes to the program.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Resolution {
    Ignore,
    Drop,
    Replace,
}

impl From<RuleFixResolution> for Resolution {
    fn from(resolution: RuleFixResolution) -> Self {
        match resolution {
            RuleFixResolution::Drop => Self::Drop,
            RuleFixResolution::Replace => Self::Replace,
        }
    }
}

/// What a program starts with where it runs: what runs before it leaves set. Programs a CAM
/// exports one per operation may count on it, such as the spindle speed an earlier one sets.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgramStart {
    /// The spindle speed set before it; None where nothing before it sets one.
    pub spindle_speed: Option<f64>,
}

/// A program with nothing before it: the first of several, or one on its own.
pub const FRESH_START: ProgramStart = ProgramStart { spindle_speed: None };

/// What a program rule finds in a program: its rule, what it says, the lines it is on and the
/// changes the rule offers, the suggested one first.
pub type ProgramFinding = Finding<ProgramFix, ()>;

/// What resolves a finding, in words: the change it suggests, else its advice; None where all
/// there is to do is keep the program as it is.
pub fn suggestion(finding: &ProgramFinding) -> Option<String> {
    finding.fixes.first().map(|fix| fix.label.clone()).or_else(|| finding.text.advice.clone())
}

/// The one-based lines of a program a finding is on.
pub fn finding_lines(finding: &ProgramFinding) -> Vec<u64> {
    finding.lines.iter().flat_map(|range| range.start..=range.end).collect()
}

/// What a program leaves set for the one after it: its last spindle speed, else what it started with.
pub fn program_end(program: &ProgramLines, start: &ProgramStart) -> ProgramStart {
    let mut state = initial_modal_state();
    for block in &program.blocks {
        state = next_modal_state(&state, block);
    }
    ProgramStart { spindle_speed: state.spindle_speed.or(start.spindle_speed) }
}

/// The program with what the program rules of `kit`'s machine find in it resolved as chosen, by
/// rule id, from its start: each rule in turn, in the rules' order, makes the change it offers
/// with the chosen resolution. Lines keep their numbers; a program nothing resolves comes back as
/// it was, byte for byte.
pub fn resolve_program(
    text: &str,
    kit: &MachineDefinition,
    resolutions: &indexmap::IndexMap<String, Resolution>,
    start: &ProgramStart,
) -> String {
    let mut subject = ProgramSubject { program: program_lines(text), start: start.clone() };
    let mut changed = false;
    for rule in rules_of::<ProgramStage>(Some(kit)) {
        let resolution = resolutions.get(rule.id()).copied().unwrap_or(Resolution::Ignore);
        if resolution == Resolution::Ignore {
            continue;
        }
        let run = RuleRun::default();
        let resolved = run_rules(std::slice::from_ref(&rule), [&subject], &run).iter().find_map(|failure| {
            let fix = failure
                .finding()
                .fixes
                .into_iter()
                .find(|fix| Resolution::from(fix.resolution) == resolution)?;
            rule.applied(&subject, &fix)
        });
        if let Some(resolved) = resolved {
            subject = resolved;
            changed = true;
        }
    }
    if changed { subject.program.lines.join("\n") } else { text.to_owned() }
}

/// An NC file operation's source with what one of its machine's rules finds in it resolved as
/// chosen, from what the operation starts with; None for an operation whose NC is not its own to
/// change (PCB, or generated), or with nothing left for the rule to find.
pub fn resolved_file_source(
    operation: &Operation,
    kit: &MachineDefinition,
    rule: &str,
    resolution: RuleFixResolution,
    start: &ProgramStart,
) -> Option<FileSource> {
    let OperationSource::File(source) = &operation.source else { return None };
    let chosen = indexmap::IndexMap::from([(rule.to_owned(), Resolution::from(resolution))]);
    let nc = resolve_program(&source.nc, kit, &chosen, start);
    if nc == source.nc {
        return None;
    }
    let mut resolved = FileSource { nc, ..source.clone() };
    // NC that came from elsewhere keeps the resolution, for its updates to resolve alike.
    if let Some(origin) = &mut resolved.origin {
        origin.resolutions.insert(rule.to_owned(), resolution.into());
    }
    Some(resolved)
}
