//! A setup's tool table: the tool numbers operations select, the library tools
//! meant for them, binding operations into the table, editing it, and the rules each entry keeps.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use openspindle_nc::block::{is_space, read_nc_block};
use openspindle_rules::{RuleFixes, RuleText};

use crate::diagnostics::{QuickFix, tool_subject};
use crate::machines::catalog::{NO_DEFINITION, definition_for_setup};
use crate::machines::definition::MachineDefinition;
use crate::nc::cam_markers::{ProgramTool, ProgramTools};
use crate::operations::operation::{Binding, Operation};
use crate::primitives::{TOOL_NUMBER_LIMIT, capitalize, tool_number_text};
use crate::rules::stages::{DiagnosticDetails, StageRule, ToolRuleSubject, ToolStage};
use crate::setup::setup::{Setup, SetupTool};

use super::tool::{Tool, ToolKind, is_probe, probe_profile};

/// Library tools meant for tool numbers (None: the implicit tool), by library tool id.
pub type ToolPreferences = BTreeMap<Option<i64>, String>;

/// The lines of a text, split at "\r\n", "\r" and "\n".
fn text_lines(text: &str) -> impl Iterator<Item = &str> {
    let mut rest = Some(text);
    std::iter::from_fn(move || {
        let current = rest?;
        match current.find(['\r', '\n']) {
            Some(at) => {
                let next = if current[at..].starts_with("\r\n") { at + 2 } else { at + 1 };
                rest = current.get(next..);
                current.get(..at)
            }
            None => {
                rest = None;
                Some(current)
            }
        }
    })
}

/// Distinct tool numbers an NC program selects. Comments and M117 text never count.
pub fn collect_tool_words(nc: &str) -> Vec<i64> {
    let mut tools = BTreeSet::new();
    for line in text_lines(nc) {
        let block = read_nc_block(line);
        if block.message.is_some() || block.problem.is_some() {
            continue;
        }
        for word in &block.words {
            if word.letter == 'T'
                && word.value.fract() == 0.0
                && word.value >= 0.0
                && word.value <= TOOL_NUMBER_LIMIT as f64
            {
                tools.insert(word.value as i64);
            }
        }
    }
    tools.into_iter().collect()
}

/// The tools an operation's NC needs: its T words, or the implicit tool when it selects none.
pub fn local_tools(nc: &str) -> Vec<Option<i64>> {
    let words = collect_tool_words(nc);
    if words.is_empty() { vec![None] } else { words.into_iter().map(Some).collect() }
}

/// The library tool meant for one of an NC program's own tool numbers: the tool whose
/// post-processor number matches; for a probe's number on `kit`'s machine, the probe numbered so,
/// else a probe its firmware needs in that number (`MachineProbing::slot` of its profile).
fn preferred_tool<'a>(kit: &MachineDefinition, local: i64, library: &'a [Tool]) -> Option<&'a Tool> {
    let numbered = |item: &&Tool| item.post_process.number == Some(local);
    if !kit.tool_numbers.is_probe(Some(local)) {
        return library.iter().find(numbered);
    }
    let slotted = |item: &&Tool| {
        probe_profile(item).is_some_and(|profile| {
            kit.probing.as_ref().is_some_and(|probing| probing.slot(profile) == Some(local))
        })
    };
    let probes = || library.iter().filter(|item| is_probe(item));
    probes().find(numbered).or_else(|| probes().find(slotted))
}

/// Library tools meant for an NC program's own tool numbers on `kit`'s machine: the tool whose
/// post-processor number matches, and the probes for its probes' numbers.
pub fn library_preferences(
    kit: &MachineDefinition,
    locals: &[Option<i64>],
    library: &[Tool],
) -> ToolPreferences {
    let mut preferred = ToolPreferences::new();
    for &local in locals {
        let Some(number) = local else { continue };
        if let Some(tool) = preferred_tool(kit, number, library) {
            preferred.insert(local, tool.id.clone());
        }
    }
    preferred
}

/// A name's words, lower case: "Spiral O Metal 3.175*12mm" is spiral, o, metal, 3.175, 12mm.
fn name_words(name: &str) -> HashSet<String> {
    name.to_lowercase()
        .split(|character: char| {
            !(character.is_ascii_lowercase() || character.is_ascii_digit() || character == '.')
        })
        .filter(|word| !word.is_empty())
        .map(str::to_string)
        .collect()
}

/// A name lower case, each run of whitespace one space.
fn spaced(name: &str) -> String {
    let mut text = String::with_capacity(name.len());
    let mut gap = false;
    for character in name.to_lowercase().chars() {
        if is_space(character) {
            if !gap {
                text.push(' ');
            }
            gap = true;
        } else {
            text.push(character);
            gap = false;
        }
    }
    text
}

/// Diameters and flute lengths within this many millimetres are the same.
const SIZE_TOLERANCE: f64 = 0.01;

fn same_size(a: Option<f64>, b: Option<f64>) -> bool {
    matches!((a, b), (Some(a), Some(b)) if (a - b).abs() <= SIZE_TOLERANCE)
}

/// How well a library tool fits a program's description of one of its tools, the better the
/// higher, compared in order: its product ID is the one the CAM wrote, its name, the vendor's or
/// its product ID is the name the CAM wrote, its flute length is the one described, how many
/// words of the names the two share, and its post-processor number is the program's. None for a
/// tool the description rules out: another kind, or another diameter.
fn fit(tool: &Tool, described: &ProgramTool) -> Option<[usize; 5]> {
    if described.diameter.is_some() && !same_size(tool.diameter, described.diameter) {
        return None;
    }
    if described.kind.as_ref().is_some_and(|kind| ToolKind::of(kind) != tool.kind) {
        return None;
    }
    let written = described.name.as_deref().map(spaced).unwrap_or_default();
    let names: Vec<String> =
        [tool.vendor_description.as_deref(), tool.product_id.as_deref(), Some(tool.name.as_str())]
            .into_iter()
            .flatten()
            .filter(|name| !name.is_empty())
            .map(spaced)
            .collect();
    let words = name_words(&written);
    let shared = names
        .iter()
        .map(|name| name_words(name).iter().filter(|word| words.contains(*word)).count())
        .max()
        .unwrap_or(0);
    let same_product = |a: &str, b: &str| !a.trim().is_empty() && spaced(a.trim()) == spaced(b.trim());
    let product = described
        .product_id
        .as_deref()
        .zip(tool.product_id.as_deref())
        .is_some_and(|(written, own)| same_product(written, own));
    Some([
        usize::from(product),
        usize::from(!written.is_empty() && names.iter().any(|name| written.starts_with(name.as_str()))),
        usize::from(same_size(tool.geometry.flute_length, described.flute_length)),
        shared,
        usize::from(tool.post_process.number == Some(described.number)),
    ])
}

/// The tool an NC program describes (`ProgramTool`), as a tool of the project: its name,
/// diameter, flute length, kind, vendor, product ID and number as the program has them; None
/// without a diameter and a kind. Its id follows from what it says, so a program imported again
/// names the same tool.
pub fn program_tool(described: &ProgramTool) -> Option<Tool> {
    let (diameter, kind) = (described.diameter?, described.kind.clone()?);
    let name = described.name.clone().unwrap_or_else(|| format!("Ø{diameter} mm {kind}"));
    let said = format!(
        "{name}|{diameter}|{:?}|{kind}|{:?}|{:?}|{}",
        described.flute_length, described.vendor, described.product_id, described.number
    );
    // FNV-1a: the same description, the same id.
    let hash = said.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
    });
    let mut tool = super::tool::create_tool(&[]);
    tool.id = format!("program-{hash:016x}");
    tool.name = name;
    tool.kind = ToolKind::of(&kind);
    tool.diameter = Some(diameter);
    tool.geometry.flute_length = described.flute_length;
    tool.vendor = described.vendor.clone();
    tool.product_id = described.product_id.clone();
    tool.post_process.number = Some(described.number);
    tool.source = Some(super::tool::ToolSource {
        format: super::tool::ToolSourceFormat::Program,
        file_name: None,
        unit: None,
        raw: None,
    });
    Some(tool)
}

/// Library tools meant for an NC program's own tool numbers, by what the program says of them
/// (`ProgramTool`): for a number it describes, the library tool the description fits best, else
/// the tool the description makes (`program_tool`), never one of another size or kind; for any
/// other number, as
/// `library_preferences` has it, unless `numbered` is off: then only a probe's slot. A
/// post-processor number alone says little: a vendor's library may give all its tools the same
/// one.
pub fn described_preferences(
    kit: &MachineDefinition,
    locals: &[Option<i64>],
    library: &[Tool],
    described: &ProgramTools,
    numbered: bool,
) -> ToolPreferences {
    let probe = |number: Option<i64>| kit.tool_numbers.is_probe(number);
    // Numbers it does not describe: a probe's slot always, others when numbers pick tools.
    let undescribed: Vec<Option<i64>> = locals
        .iter()
        .copied()
        .filter(|local| {
            local.is_some_and(|number| probe(*local) || (numbered && !described.contains_key(&number)))
        })
        .collect();
    let mut preferred = library_preferences(kit, &undescribed, library);
    for &local in locals {
        let Some(number) = local else { continue };
        if probe(local) {
            continue;
        }
        let Some(description) = described.get(&number) else { continue };
        let mut best: Option<(&Tool, [usize; 5])> = None;
        for tool in library {
            if let Some(score) = fit(tool, description)
                && best.is_none_or(|(_, best)| score > best)
            {
                best = Some((tool, score));
            }
        }
        let chosen =
            best.map(|(tool, _)| tool.id.clone()).or_else(|| program_tool(description).map(|tool| tool.id));
        if let Some(id) = chosen {
            preferred.insert(local, id);
        }
    }
    preferred
}

/// The library tools an operation's bindings hold on its setup, by the operation's own numbers.
pub fn bound_tools(plate: &Setup, operation: &Operation) -> ToolPreferences {
    let mut bound = ToolPreferences::new();
    for binding in &operation.tools {
        let tool_id = plate
            .tools
            .iter()
            .find(|tool| tool.number == binding.setup)
            .and_then(|tool| tool.tool_id.clone());
        if let Some(tool_id) = tool_id {
            bound.insert(binding.local, tool_id);
        }
    }
    bound
}

/// What `bind_tools` binds with.
#[derive(Clone, Copy, Default)]
pub struct BindOptions<'a> {
    /// Library tool intended for a local number (PCB choices).
    pub preferred: Option<&'a ToolPreferences>,
    pub library: Option<&'a [Tool]>,
}

/// A setup with an operation's tools bound, and the operation as bound.
#[derive(Debug, Clone)]
pub struct BoundOperation {
    pub setup: Setup,
    pub operation: Operation,
}

/// Binds an operation's tools into the setup's table, by the tool numbers of the setup's machine
/// (`ToolNumbers`). Existing bindings stay; numbers its firmware keeps (its probes') keep their
/// number; a library tool already in the table is reused; otherwise the operation's own number,
/// the tool's post-processor number, or else the lowest free number, whichever first is free and
/// one a cutting tool of the machine takes. On a machine no machine definition has, nothing is bound.
pub fn bind_tools(
    plate: &Setup,
    operation: &Operation,
    locals: &[Option<i64>],
    options: BindOptions<'_>,
) -> BoundOperation {
    let Some(kit) = definition_for_setup(plate) else {
        return BoundOperation { setup: plate.clone(), operation: operation.clone() };
    };
    let numbers = &kit.tool_numbers;
    let mut table: Vec<SetupTool> = plate.tools.clone();
    let mut used: HashSet<Option<i64>> = table.iter().map(|tool| tool.number).collect();
    let mut bindings: Vec<Binding> = vec![];
    for &local in locals {
        let existing = operation.tools.iter().find(|binding| binding.local == local);
        if let Some(existing) = existing
            && table.iter().any(|tool| tool.number == existing.setup)
        {
            bindings.push(*existing);
            continue;
        }
        let tool_id = options.preferred.and_then(|preferred| preferred.get(&local)).cloned();
        let number = if local.is_none() || numbers.kept(local).is_some() {
            local
        } else {
            let holder = tool_id.as_deref().filter(|id| !id.is_empty()).and_then(|id| {
                table.iter().find(|tool| {
                    tool.tool_id.as_deref() == Some(id)
                        && tool.number.is_some()
                        && numbers.kept(tool.number).is_none()
                })
            });
            let post = options
                .library
                .and_then(|library| library.iter().find(|tool| Some(tool.id.as_str()) == tool_id.as_deref()))
                .and_then(|tool| tool.post_process.number);
            let free = |number: Option<i64>| {
                number
                    .is_some_and(|number| numbers.refusal(number).is_none() && !used.contains(&Some(number)))
            };
            match holder {
                Some(holder) => holder.number,
                None if free(local) => local,
                None if free(post) => post,
                // Every number taken: it shares its own.
                None => numbers.lowest_free(&used).or(local),
            }
        };
        match table.iter_mut().find(|tool| tool.number == number) {
            None => {
                table.push(SetupTool { number, tool_id: tool_id.clone() });
                used.insert(number);
            }
            Some(entry) => {
                if entry.tool_id.is_none() && tool_id.is_some() {
                    entry.tool_id = tool_id.clone();
                }
            }
        }
        bindings.push(Binding { local, setup: number });
    }
    let mut next = operation.clone();
    next.tools = bindings;
    let mut bound = plate.clone();
    bound.tools = table;
    for item in &mut bound.operations {
        if item.id == operation.id {
            *item = next.clone();
        }
    }
    BoundOperation { operation: next, setup: prune_tools(bound) }
}

/// Drops table entries no operation binds and keeps the table ordered.
pub fn prune_tools(mut plate: Setup) -> Setup {
    let bound: HashSet<Option<i64>> = plate
        .operations
        .iter()
        .flat_map(|operation| operation.tools.iter().map(|binding| binding.setup))
        .collect();
    plate.tools.retain(|tool| bound.contains(&tool.number));
    plate.tools.sort_by_key(|tool| tool.number.unwrap_or(-1));
    plate
}

fn rebind(plate: &Setup, from: i64, to: i64) -> Setup {
    let mut next = plate.clone();
    for operation in &mut next.operations {
        if operation.tools.iter().any(|binding| binding.setup == Some(from)) {
            operation.revision += 1;
            for binding in &mut operation.tools {
                if binding.setup == Some(from) {
                    binding.setup = Some(to);
                }
            }
        }
    }
    next
}

/// Puts a library tool in a table entry. When another numbered entry already holds that tool,
/// the two merge into the existing number, so the machine never changes to the same tool twice.
pub fn assign_tool(plate: &Setup, number: Option<i64>, tool_id: Option<&str>) -> Result<Setup, String> {
    let Some(at) = plate.tools.iter().position(|tool| tool.number == number) else {
        return Err(format!("{} is not in this setup's tool table.", capitalize(&tool_number_text(number))));
    };
    let numbers = &definition_for_setup(plate).ok_or(NO_DEFINITION)?.tool_numbers;
    let holder = match (tool_id, number) {
        (Some(tool_id), Some(_)) if numbers.kept(number).is_none() => plate.tools.iter().find(|tool| {
            tool.tool_id.as_deref() == Some(tool_id)
                && tool.number != number
                && tool.number.is_some()
                && numbers.kept(tool.number).is_none()
        }),
        _ => None,
    };
    if let (Some(to), Some(from)) = (holder.and_then(|holder| holder.number), number) {
        return Ok(prune_tools(rebind(plate, from, to)));
    }
    let mut next = plate.clone();
    if let Some(entry) = next.tools.get_mut(at) {
        entry.tool_id = tool_id.map(str::to_string);
    }
    Ok(next)
}

/// Puts library tools on an operation's own tool numbers, in order (numbers its NC does not
/// select are ignored). An entry only this operation uses is assigned like `assign_tool`; an
/// entry other operations share keeps its tool, and this operation moves to an entry holding the
/// new tool or to a free number. The program's implicit tool and the numbers the machine's
/// firmware keeps (its probes') are one entry per setup, so those are assigned in place.
pub fn assign_operation_tools(
    plate: &Setup,
    operation_id: &str,
    tools: &[(Option<i64>, String)],
    library: &[Tool],
) -> Result<Setup, String> {
    let numbers = &definition_for_setup(plate).ok_or(NO_DEFINITION)?.tool_numbers;
    let mut current = plate.clone();
    for (local, tool_id) in tools {
        let Some(operation) = current.operations.iter().find(|item| item.id == operation_id) else {
            return Err("The operation no longer exists.".to_string());
        };
        let Some(at) = operation.tools.iter().position(|item| item.local == *local) else { continue };
        let Some(binding) = operation.tools.get(at) else { continue };
        let entry = current.tools.iter().find(|tool| tool.number == binding.setup);
        if entry.is_some_and(|entry| entry.tool_id.as_deref() == Some(tool_id.as_str())) {
            continue;
        }
        let shared = current.operations.iter().any(|item| {
            item.id != operation_id && item.tools.iter().any(|other| other.setup == binding.setup)
        });
        if !shared || binding.setup.is_none() || numbers.kept(binding.setup).is_some() {
            current = assign_tool(&current, binding.setup, Some(tool_id))?;
            continue;
        }
        let mut detached = operation.clone();
        detached.tools.remove(at);
        let locals: Vec<Option<i64>> = operation.tools.iter().map(|item| item.local).collect();
        let mut without = current.clone();
        for item in &mut without.operations {
            if item.id == operation_id {
                *item = detached.clone();
            }
        }
        let preferred = ToolPreferences::from([(*local, tool_id.clone())]);
        current = bind_tools(
            &prune_tools(without),
            &detached,
            &locals,
            BindOptions { preferred: Some(&preferred), library: Some(library) },
        )
        .setup;
    }
    Ok(current)
}

/// Explicitly moves a table entry, and every operation that runs as it, to another free number a
/// cutting tool of the setup's machine takes (`ToolNumbers`). The numbers its firmware keeps
/// stay theirs.
pub fn renumber_tool(plate: &Setup, from: i64, to: i64) -> Result<Setup, String> {
    if from == to {
        return Ok(plate.clone());
    }
    let numbers = &definition_for_setup(plate).ok_or(NO_DEFINITION)?.tool_numbers;
    if let Some(kept) = numbers.kept(Some(from)) {
        return Err(format!("T{from} stays the {}'s.", kept.name));
    }
    if let Some(refusal) = numbers.refusal(to) {
        return Err(refusal);
    }
    if !plate.tools.iter().any(|tool| tool.number == Some(from)) {
        return Err(format!("T{from} is not in use."));
    }
    if plate.tools.iter().any(|tool| tool.number == Some(to)) {
        return Err(format!("T{to} is already in use."));
    }
    let mut moved = rebind(plate, from, to);
    for tool in &mut moved.tools {
        if tool.number == Some(from) {
            tool.number = Some(to);
        }
    }
    Ok(prune_tools(moved))
}

/// Each entry of a setup's tool table, with the library tool it names and what the setup's
/// machine keeps its number for, as the tool rules test them; none on a machine no machine definition has.
pub fn tool_rule_subjects<'a>(plate: &'a Setup, library: &'a [Tool]) -> Vec<ToolRuleSubject<'a>> {
    let Some(kit) = definition_for_setup(plate) else { return Vec::new() };
    let numbers = &kit.tool_numbers;
    plate
        .tools
        .iter()
        .map(|entry| ToolRuleSubject {
            entry,
            kept: numbers.kept(entry.number).copied(),
            tool: entry.tool_id.as_deref().and_then(|id| library.iter().find(|item| item.id == id)),
        })
        .collect()
}

/// An entry's gates: once one fails, the later ones do not apply to it.
const TOOL_CHAIN: &str = "tool";

/// What a tool rule offers for an entry: putting another library tool in it.
fn assign_tool_fixes<'a>() -> RuleFixes<ToolStage<'a>> {
    RuleFixes {
        offer: |failure| vec![QuickFix::AssignTool { tool_number: failure.first.entry.number }],
        apply: None,
    }
}

/// What a tool rule says of an entry.
fn explain_entry(
    subject: &ToolRuleSubject<'_>,
    problem: fn(&ToolRuleSubject<'_>) -> String,
) -> RuleText<DiagnosticDetails> {
    let number = subject.entry.number;
    RuleText {
        problem: problem(subject),
        advice: None,
        worst: None,
        details: DiagnosticDetails { about: Some(tool_subject(number)), places: None, reason: None },
    }
}

/// Whether the machine keeps an entry's number for a probe.
fn probe_number(subject: &ToolRuleSubject<'_>) -> bool {
    subject.kept.is_some_and(|kept| kept.probe)
}

fn unassigned_problem(subject: &ToolRuleSubject<'_>) -> String {
    format!("{} has no tool assigned.", capitalize(&tool_number_text(subject.entry.number)))
}

fn missing_problem(subject: &ToolRuleSubject<'_>) -> String {
    let number = subject.entry.number;
    format!("{} uses a tool that is no longer in the library.", capitalize(&tool_number_text(number)))
}

fn probe_slot_problem(subject: &ToolRuleSubject<'_>) -> String {
    let name = subject.kept.map_or("probe", |kept| kept.name);
    format!("{} is the {name} slot; assign a probe.", tool_number_text(subject.entry.number))
}

fn probe_elsewhere_problem(subject: &ToolRuleSubject<'_>) -> String {
    let number = subject.entry.number;
    format!("{} would cut with the probe; assign a cutting tool.", capitalize(&tool_number_text(number)))
}

/// What each entry of a setup's tool table needs, which blocks Run: a library tool that is still
/// in the library, and a probe exactly in a number the machine keeps for a probe (`ToolNumbers`).
/// The table itself never changes on its own.
pub fn tool_rules<'a>() -> Vec<StageRule<ToolStage<'a>>> {
    vec![
        StageRule::<ToolStage>::error(
            "tool-unassigned",
            "Tool Assigned",
            "Every entry of the setup's tool table needs a library tool.",
            |subject, _| subject.entry.tool_id.is_some(),
            |failure| explain_entry(failure.first, unassigned_problem),
        )
        .chain(TOOL_CHAIN)
        .fixes(assign_tool_fixes()),
        StageRule::<ToolStage>::error(
            "tool-missing",
            "Tool in the Library",
            "The library tool an entry names must still be in the library: removing it there leaves the entry as it is.",
            |subject, _| subject.entry.tool_id.is_none() || subject.tool.is_some(),
            |failure| explain_entry(failure.first, missing_problem),
        )
        .chain(TOOL_CHAIN)
        .fixes(assign_tool_fixes()),
        StageRule::<ToolStage>::error(
            "tool-probe-slot",
            "Probe in Its Slot",
            "Only a probe fills a number the machine keeps for a probe, such as the Z1's T0 and T9999.",
            |subject, _| subject.tool.is_none_or(|tool| !probe_number(subject) || is_probe(tool)),
            |failure| explain_entry(failure.first, probe_slot_problem),
        )
        .chain(TOOL_CHAIN)
        .fixes(assign_tool_fixes()),
        StageRule::<ToolStage>::error(
            "tool-probe-elsewhere",
            "Probe Only in Its Slot",
            "A probe fills nothing but a probe slot; anywhere else, the machine would cut with it.",
            |subject, _| subject.tool.is_none_or(|tool| probe_number(subject) || !is_probe(tool)),
            |failure| explain_entry(failure.first, probe_elsewhere_problem),
        )
        .chain(TOOL_CHAIN)
        .fixes(assign_tool_fixes()),
    ]
}
