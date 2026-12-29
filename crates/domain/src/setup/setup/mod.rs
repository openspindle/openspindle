//! A setup: its assembly on the machine (an assembly of occurrences of models), its tool table and its
//! operations.

use std::collections::HashSet;

use openspindle_machine_contract::Invalid;
use openspindle_machine_contract::assists::SetupAssists;
use openspindle_machine_contract::primitives::utf16_length;
use serde::{Deserialize, Deserializer, Serialize};

use super::composition::SetupModels;
use crate::models::composition::{Assembly, Model, Occurrence};
use crate::operations::operation::{Operation, OperationSource, ProbingSource};
use crate::primitives::{
    check, new_id, tool_number_text, validate_entity_id, validate_text, validate_tool_number,
};
use openspindle_nc::numbers::trim_space;

mod assembly;
pub use assembly::*;

/// One entry of the setup's tool table. The setup owns the T numbers; operations bind their
/// own tool numbers to these entries. `number: None` is the implicit tool of a program that
/// selects none. `tool_id` refers to the tool library and may dangle after a library delete.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetupTool {
    pub number: Option<i64>,
    pub tool_id: Option<String>,
}

impl SetupTool {
    pub fn validate(&self) -> Result<(), Invalid> {
        self.number.map_or(Ok(()), validate_tool_number)?;
        self.tool_id.as_deref().map_or(Ok(()), validate_entity_id)
    }
}

/// Named selection of program sections, by stable section id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Group {
    pub id: String,
    #[serde(deserialize_with = "crate::primitives::trimmed")]
    pub name: String,
    pub section_ids: Vec<String>,
}

impl Group {
    pub fn validate(&self) -> Result<(), Invalid> {
        validate_entity_id(&self.id)?;
        validate_text(&self.name)?;
        check(
            self.section_ids.iter().all(|id| (1..=400).contains(&utf16_length(id))),
            "Expected a section id of 1 to 400 characters.",
        )?;
        check(self.section_ids.len() <= 10_000, "Too many sections.")
    }
}

/// Something an import changed that the user should review.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetupNotice {
    pub id: String,
    pub message: String,
    pub created_at: f64,
    /// Said by setting the setup up from its program (`with_program_setup`): setting it up again
    /// replaces it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub from_program: bool,
}

impl SetupNotice {
    pub fn validate(&self) -> Result<(), Invalid> {
        validate_entity_id(&self.id)?;
        check(
            (1..=1000).contains(&utf16_length(&self.message)),
            "Expected a message of 1 to 1000 characters.",
        )
    }
}

/// How Probe anchor's setups' ids begin ("probe-anchor-1").
pub const PROBE_ANCHOR_PREFIX: &str = "probe-anchor-";

/// The most notices a setup holds.
pub const NOTICE_LIMIT: usize = 100;

/// What makes a setup inconsistent: repeated operation ids or table numbers, and bindings the
/// tool table cannot serve. The compiler rewrites an operation's T words through its bindings,
/// so each binds its own number once, to an entry of the table; the program's tool (NC that
/// selects none) and numbered tools never bind each other.
fn setup_issues(setup: &Assembly, tools: &[SetupTool], operations: &[Operation]) -> Vec<String> {
    let mut issues = Vec::new();
    for operation in operations {
        if let OperationSource::Probing(ProbingSource::Origin(origin)) = &operation.source
            && let Some(issue) = origin.params.setup_issue(setup.stock.as_ref())
        {
            issues.push(issue.to_owned());
        }
    }
    let mut operation_ids = HashSet::new();
    for operation in operations {
        if !operation_ids.insert(operation.id.as_str()) {
            issues.push(format!("Operation id \"{}\" appears more than once.", operation.id));
        }
    }
    let mut numbers = HashSet::new();
    for tool in tools {
        if !numbers.insert(tool.number) {
            issues.push(format!("The tool table lists {} more than once.", tool_number_text(tool.number)));
        }
    }
    for operation in operations {
        let mut locals = HashSet::new();
        for binding in &operation.tools {
            let binds = format!("Operation \"{}\" binds {}", operation.name, tool_number_text(binding.local));
            let target = tool_number_text(binding.setup);
            if !locals.insert(binding.local) {
                issues.push(format!("{binds} more than once."));
            }
            if binding.local.is_none() != binding.setup.is_none() {
                issues.push(format!(
                    "{binds} to {target}: numbered tools bind numbered entries, and the program's tool binds the program's tool."
                ));
            } else if !numbers.contains(&binding.setup) {
                issues.push(format!("{binds} to {target}, which is not in the tool table."));
            }
        }
    }
    issues
}

/// A setup's name as `setup_name` reads it: empty, or text, trimmed. Blank text stays as it
/// is, which is not a name.
fn setup_name<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    let name = String::deserialize(deserializer)?;
    let text = trim_space(&name);
    Ok(if text.is_empty() { name } else { text.to_owned() })
}

/// "Setup N": how a setup without a name shows, numbered by its place in the workspace.
pub fn numbered_setup(index: usize) -> String {
    format!("Setup {}", index + 1)
}

/// How a setup shows: its name, or its number while it has none (`index` counts from 0).
pub fn setup_label(plate: &Setup, index: usize) -> String {
    if plate.name.is_empty() { numbered_setup(index) } else { plate.name.clone() }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Setup {
    pub id: String,
    /// Empty until the user names it, and the setup shows as "Setup N" meanwhile.
    #[serde(deserialize_with = "setup_name")]
    pub name: String,
    /// Its setup: its machine's occurrence, and the occurrences of models placed on it, the stock and the work
    /// origin among them (`composition`).
    pub assembly: Assembly,
    /// Its assist policy: every operation machines with it.
    pub assists: SetupAssists,
    pub tools: Vec<SetupTool>,
    pub operations: Vec<Operation>,
    pub groups: Vec<Group>,
    pub notices: Vec<SetupNotice>,
    pub example: bool,
    /// Its stock is the one its program describes, which setting it up from its program again
    /// sets again; false for a stock the user chose, which stays.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stock_from_program: bool,
    /// The models its occurrences are of besides the machine definitions', as its workspace has them (`SetupModels`),
    /// which no file holds.
    #[serde(skip)]
    pub models: SetupModels,
}

impl Setup {
    pub fn validate(&self) -> Result<(), Invalid> {
        validate_entity_id(&self.id)?;
        if !self.name.is_empty() {
            validate_text(&self.name)?;
        }
        self.assembly.validate()?;
        for tool in &self.tools {
            tool.validate()?;
        }
        check(self.tools.len() <= 100, "Too many tools.")?;
        for operation in &self.operations {
            operation.validate()?;
        }
        check(self.operations.len() <= 100, "Too many operations.")?;
        for group in &self.groups {
            group.validate()?;
        }
        check(self.groups.len() <= 500, "Too many groups.")?;
        for notice in &self.notices {
            notice.validate()?;
        }
        check(self.notices.len() <= NOTICE_LIMIT, "Too many notices.")?;
        match setup_issues(&self.assembly, &self.tools, &self.operations).into_iter().next() {
            Some(issue) => Err(Invalid::new(issue)),
            None => Ok(()),
        }
    }

    /// Its stock's occurrence; None without stock.
    pub fn stock(&self) -> Option<&Occurrence> {
        self.assembly.stock_occurrence()
    }
}

/// A setup as its program sets it up, as the program's importer worked it out against the setup:
/// the setup's assembly with the program's stock (a model of the project's), the program's fixtures
/// and where they are, the work origin and the part; the models of the project's it now uses that
/// it did not (its stock's, fixtures found in the library), and what to say.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgramAssembly {
    pub assembly: Assembly,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<Model>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notices: Vec<String>,
}

/// The setup set up as its program describes it again (`program`): its setup the program's, its
/// notices from setting it up from its program before giving way to the new ones, one said again
/// keeping its date; new ones are dated `now` (ms since the epoch).
pub fn with_program_assembly(plate: &Setup, program: &ProgramAssembly, now: f64) -> Setup {
    let mut kept: Vec<SetupNotice> =
        plate.notices.iter().filter(|item| !item.from_program).cloned().collect();
    kept.extend(program.notices.iter().map(|message| {
        let before = plate.notices.iter().find(|item| item.from_program && item.message == *message);
        before.cloned().unwrap_or_else(|| SetupNotice { from_program: true, ..notice(message, now) })
    }));
    Setup { assembly: program.assembly.clone(), notices: kept, stock_from_program: true, ..plate.clone() }
}

/// A new setup, without a name until the user gives it one.
pub fn create_setup(setup: Assembly, operations: Vec<Operation>) -> Setup {
    Setup {
        id: new_id(),
        name: String::new(),
        assembly: setup,
        assists: SetupAssists::DEVICE,
        tools: Vec::new(),
        operations,
        groups: Vec::new(),
        notices: Vec::new(),
        example: false,
        stock_from_program: false,
        models: SetupModels::default(),
    }
}

/// A notice of `message`, dated `now` (ms since the epoch, as `Date.now()`).
pub fn notice(message: &str, now: f64) -> SetupNotice {
    SetupNotice { id: new_id(), message: message.to_owned(), created_at: now, from_program: false }
}
