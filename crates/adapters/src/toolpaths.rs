//! The domain's compiler (`compile_setup`) as the app's `ToolpathProvider`.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use openspindle_domain::compile::compile::{CompiledSetup, PauseReason, compile_setup};
use openspindle_domain::compile::inputs::compiled_view;
use openspindle_domain::compile::operation_settings::{SpindleLinked, operation_settings};
use openspindle_domain::compile::sections::SectionKind;
use openspindle_domain::geometry::polyline::simplify_moves;
use openspindle_domain::machines::catalog::definition_for_setup;
use openspindle_domain::models::composition::{Model, OccurrenceSource};
use openspindle_domain::operations::operation::OperationSource;
use openspindle_domain::operations::toolpath_parts::{part_point, suppressed_parts};
use openspindle_domain::setup::setup::Setup;
use openspindle_domain::workspace::machine_program::simulated_bed_of;
use openspindle_domain::workspace::workspace::WorkspaceState;
use openspindle_machine_contract::assists::AssistMode;
use openspindle_nc::block::first_tool_change;
use openspindle_nc::events::{ProgramEventKind, program_steps};
use openspindle_nc::gcode::GCodeSegment;
use openspindle_ports::{
    self as ports, MoveKind, OperationId, OperationParts, PlanKey, SetupId, ToolpathData, ToolpathError,
    ToolpathProvider, WorkspaceDoc,
};
use sha2::{Digest, Sha256};

use crate::machine_program::{machine_program, machine_timing};
use crate::probe_preview;
use crate::workspace::{PlanKeys, domain_doc};

/// Bump when this adapter's mapping or the domain's compiler changes what a setup compiles to,
/// so an old key never names a new program.
const COMPILER_VERSION: &str = "openspindle-domain compile_setup/4";

/// Mixed into a key whose JSON could not be written, so that key never matches another.
static UNIQUE: AtomicU64 = AtomicU64::new(0);

/// The value's JSON; when it cannot be written, a value no other key has, so the setup always
/// compiles again rather than reuse a program made of something else.
fn json_or_unique(json: serde_json::Result<Vec<u8>>, what: &str) -> Vec<u8> {
    json.unwrap_or_else(|error| {
        log::warn!("could not write the {what} for a plan key ({error}); the setup compiles every time");
        let unique = UNIQUE.fetch_add(1, Ordering::Relaxed);
        format!("unkeyed:{}:{unique}", std::process::id()).into_bytes()
    })
}

/// A setup's plan key: sha256 of the compiler version, the setup's JSON as compiling reads it
/// (`compiled_view`: without where it places the part), the models its occurrences there are of, and
/// the tools' and the rule settings' JSON (`library`), which the design rules check the setup
/// against.
///
/// What makes or checks the program reads only those (`compile::inputs`); the part and its
/// placement are the reference rules', checked apart (`reference_diagnostics`).
///
/// The project's stock is in the key through the setup's JSON, which holds it (its stock occurrence,
/// kept the project's by the domain). The models are not in the setup's JSON (`Setup::models`):
/// a model edited in the Models library changes the key through them.
fn content_key(plate: &Setup, library: &[u8]) -> PlanKey {
    let view = compiled_view(plate);
    let used: Vec<&Model> = plate
        .models
        .0
        .iter()
        .filter(|model| {
            view.assembly
                .occurrences()
                .into_iter()
                .any(|member| matches!(&member.model, OccurrenceSource::Model { id } if *id == model.id))
        })
        .collect();
    let mut hasher = Sha256::new();
    hasher.update(COMPILER_VERSION.as_bytes());
    hasher.update([0]);
    hasher.update(json_or_unique(serde_json::to_vec(&*view), "setup"));
    hasher.update([0]);
    hasher.update(json_or_unique(serde_json::to_vec(&used), "models"));
    hasher.update([0]);
    hasher.update(library);
    let digest: [u8; 32] = hasher.finalize().into();
    let mut first = [0u8; 8];
    first.copy_from_slice(&digest[..8]);
    PlanKey(u64::from_le_bytes(first))
}

/// Every setup's plan key. A setup the document shares with `seed`'s (the same `Arc`, with the
/// same tools `Arc` and equal rule settings) keeps its key there; only new and changed setups
/// are written out and hashed. Keys are of content, so a setup keeps its key across open and
/// save.
pub(crate) fn plan_keys(state: &WorkspaceState, seed: Option<&PlanKeys>) -> PlanKeys {
    let seed = seed
        .filter(|seed| Arc::ptr_eq(&seed.tools, &state.tools) && seed.rule_settings == state.rule_settings);
    let mut library: Option<Vec<u8>> = None;
    let plates = state
        .setups
        .iter()
        .map(|plate| {
            let id = SetupId::new(plate.id.clone());
            let shared =
                seed.and_then(|seed| seed.setups.get(&id)).filter(|(seen, _)| Arc::ptr_eq(seen, plate));
            let key = match shared {
                Some((_, key)) => *key,
                None => {
                    let library = library.get_or_insert_with(|| {
                        let mut bytes = json_or_unique(serde_json::to_vec(&state.tools), "tools");
                        bytes.push(0);
                        bytes.extend(json_or_unique(
                            serde_json::to_vec(&state.rule_settings),
                            "rule settings",
                        ));
                        bytes
                    });
                    content_key(plate, library)
                }
            };
            (id, (plate.clone(), key))
        })
        .collect();
    PlanKeys { tools: state.tools.clone(), rule_settings: state.rule_settings.clone(), setups: plates }
}

/// The domain's toolpath provider.
#[derive(Debug, Default)]
pub struct DomainToolpaths;

impl DomainToolpaths {
    pub fn new() -> Self {
        Self
    }
}

impl ToolpathProvider for DomainToolpaths {
    fn key(&self, doc: &WorkspaceDoc, plate: &SetupId) -> Option<PlanKey> {
        let doc = domain_doc(doc)?;
        doc.keys
            .get_or_init(|| Arc::new(plan_keys(&doc.state, doc.seed.as_deref())))
            .setups
            .get(plate)
            .map(|(_, key)| *key)
    }

    fn compute(&self, doc: &WorkspaceDoc, plate: &SetupId) -> Result<Arc<ToolpathData>, ToolpathError> {
        let key = self.key(doc, plate).ok_or_else(|| ToolpathError::NoSetup(plate.clone()))?;
        let state = &domain_doc(doc).ok_or(ToolpathError::ForeignDoc)?.state;
        let found = state
            .setups
            .iter()
            .find(|candidate| candidate.id == plate.0)
            .ok_or_else(|| ToolpathError::NoSetup(plate.clone()))?;
        // Only what the key names: the setup as compiling reads it.
        let view = compiled_view(found);
        let found: &Setup = &view;
        let compiled = compile_setup(found, &state.tools);
        // The moves as the machine makes them, its firmware's own included; the program, its
        // sections and its diagnostics stay as compiled.
        let segments = &machine_program(found, &compiled.program);
        let Moves { from, to, kind, line } = moves(segments);
        let data = ToolpathData::new(
            key,
            compiled.program.lines.join("\n").into(),
            from,
            to,
            kind,
            line,
            simulated_bed_of(found),
            crate::diagnostics::setup_diagnostics(found, &compiled, state),
        )?;
        let (operation, operations, sections, pause_points) = program_structure(found, &compiled, segments);
        let data = data
            .with_operations(operation, operations, sections)?
            .with_pause_points(pause_points)?
            .with_parts(parts(found));
        let runs = drawn_runs(&data);
        let data = data.with_drawn(&runs)?;
        let first_tool = first_tool_change(&data.program)
            .filter(|tool| tool.fract() == 0.0 && tool.abs() <= f64::from(i32::MAX));
        let data = data.with_first_tool_change(first_tool.map(|tool| tool as i32));
        let (steps, events) = steps(&data.program);
        let data = data.with_steps(steps, events);
        let pauses = Arc::clone(&data.pauses);
        let data = data.with_pauses_and_probing(pauses, probe_preview::previews(found, &compiled, segments));
        let data = data.with_ghosts(probe_preview::ghosts(found, &state.tools));
        log::debug!(
            "compiled setup {plate}: {} moves, drawn as {}, {} diagnostics",
            data.len(),
            data.drawn.len(),
            data.diagnostics.len()
        );
        Ok(Arc::new(data))
    }

    fn reference_diagnostics(&self, doc: &WorkspaceDoc, plate: &SetupId) -> Vec<ports::ToolpathDiagnostic> {
        let Some(doc) = domain_doc(doc) else { return Vec::new() };
        let state = &doc.state;
        state
            .setups
            .iter()
            .find(|candidate| candidate.id == plate.0)
            .map(|found| crate::diagnostics::reference_diagnostics(found))
            .unwrap_or_default()
    }

    fn run_failures(
        &self,
        doc: &WorkspaceDoc,
        plate: Option<&SetupId>,
        machine: &ports::MachineSnapshot,
    ) -> Vec<ports::ToolpathDiagnostic> {
        crate::run::run_failures(doc, plate, machine)
    }

    fn timing(
        &self,
        doc: &WorkspaceDoc,
        plate: &SetupId,
        data: &ToolpathData,
        machine: Option<ports::TimingMachine<'_>>,
    ) -> Option<ports::MoveTiming> {
        if self.key(doc, plate) != Some(data.key) {
            return None;
        }
        let state = &domain_doc(doc)?.state;
        let found = state.setups.iter().find(|candidate| candidate.id == plate.0)?;
        // The setup as compiling read it, as `compute` placed the moves.
        let view = compiled_view(found);
        machine_timing(&view, &data.program, data.len(), machine)
    }
}

/// How far a drawn move may lie from the ends of the moves it stands for, mm: well under a pixel
/// at the closest zoom.
const DRAWN_TOLERANCE: f64 = 0.01;

/// The runs of `data`'s moves the 3D view draws as one move each (`simplify_moves`): consecutive
/// moves of one kind and one operation, within `DRAWN_TOLERANCE` of their straight line.
pub(crate) fn drawn_runs(data: &ToolpathData) -> Vec<std::ops::Range<usize>> {
    let point = |point: &[f32; 3]| point.map(f64::from);
    let from: Vec<[f64; 3]> = data.from.iter().map(point).collect();
    let to: Vec<[f64; 3]> = data.to.iter().map(point).collect();
    let joins =
        |a: usize, b: usize| data.kind[a] == data.kind[b] && data.operation.get(a) == data.operation.get(b);
    simplify_moves(&from, &to, joins, DRAWN_TOLERANCE)
}

/// The moves of a toolpath, one entry per segment in each.
pub(crate) struct Moves {
    pub(crate) from: Arc<[[f32; 3]]>,
    pub(crate) to: Arc<[[f32; 3]]>,
    pub(crate) kind: Arc<[MoveKind]>,
    pub(crate) line: Arc<[u32]>,
}

/// The segments as the ports' moves: their ends, kinds and lines.
pub(crate) fn moves(segments: &[GCodeSegment]) -> Moves {
    let point = |point: [f64; 3]| point.map(|value| value as f32);
    Moves {
        from: segments.iter().map(|segment| point(segment.start)).collect(),
        to: segments.iter().map(|segment| point(segment.end)).collect(),
        kind: segments
            .iter()
            .map(|segment| match segment {
                segment if segment.probing => MoveKind::Probe,
                segment if segment.rapid => MoveKind::Rapid,
                segment if segment.arc => MoveKind::Arc,
                _ => MoveKind::Feed,
            })
            .collect(),
        line: segments.iter().map(|segment| u32::try_from(segment.line).unwrap_or(u32::MAX)).collect(),
    }
}

/// A 1-based line as the ports count it.
fn line(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

/// An assist's mode as the run sets it: on, off, or left to the machine (unknown here).
fn linked(mode: AssistMode) -> Option<bool> {
    match mode {
        AssistMode::On => Some(true),
        AssistMode::Off => Some(false),
        AssistMode::Device => None,
    }
}

fn section_kind(kind: SectionKind) -> ports::SectionKind {
    match kind {
        SectionKind::ToolChange => ports::SectionKind::ToolChange,
        SectionKind::Probe => ports::SectionKind::Probe,
        SectionKind::SingleSurface => ports::SectionKind::SingleSurface,
        SectionKind::Scan => ports::SectionKind::Scan,
        SectionKind::Toolpath => ports::SectionKind::Toolpath,
        SectionKind::Setup => ports::SectionKind::Setup,
        SectionKind::End => ports::SectionKind::End,
        SectionKind::Metadata => ports::SectionKind::Metadata,
        SectionKind::Pause => ports::SectionKind::Pause,
        SectionKind::Message => ports::SectionKind::Message,
    }
}

fn pause_reason(reason: PauseReason) -> ports::PauseReason {
    match reason {
        PauseReason::StopBefore => ports::PauseReason::StopBefore,
        PauseReason::Review => ports::PauseReason::Review,
        PauseReason::Program => ports::PauseReason::Program,
    }
}

type Structure =
    (Arc<[u16]>, Arc<[ports::OperationSpan]>, Arc<[ports::SectionSpan]>, Arc<[ports::PausePoint]>);

/// A program's steps and the events on them (`program_steps`).
fn steps(program: &str) -> (Arc<[u32]>, Arc<[ports::ProgramEvent]>) {
    let read = program_steps(program);
    let line = |line: usize| u32::try_from(line).unwrap_or(u32::MAX);
    let events = read
        .events
        .iter()
        .map(|event| ports::ProgramEvent {
            line: line(event.line),
            kind: match event.kind {
                ProgramEventKind::SpindleOn { counterclockwise } => {
                    ports::ProgramEventKind::SpindleOn { counterclockwise }
                }
                ProgramEventKind::SpindleOff => ports::ProgramEventKind::SpindleOff,
                ProgramEventKind::ProgramEnd => ports::ProgramEventKind::ProgramEnd,
            },
        })
        .collect();
    (read.lines.into_iter().map(line).collect(), events)
}

/// The program's operations (with what each sets the machine to), sections and pause points, and
/// the operation each of `segments` (the moves drawn) belongs to, from one compile.
/// Whether the setup's operation `id` is a probing whose run reports contacts.
pub(crate) fn reports_contacts(plate: &Setup, id: &str) -> bool {
    plate.operations.iter().find(|operation| operation.id == id).is_some_and(|operation| {
        matches!(&operation.source, OperationSource::Probing(source) if source.task().reports_contacts())
    })
}

fn program_structure(plate: &Setup, compiled: &CompiledSetup, segments: &[GCodeSegment]) -> Structure {
    let assists = &plate.assists;
    let settings = operation_settings(
        &compiled.program,
        &compiled.spans,
        definition_for_setup(plate),
        SpindleLinked { vacuum: linked(assists.vacuum), spindle_air: linked(assists.blow) },
    );
    let spans: Vec<ports::OperationSpan> = compiled
        .spans
        .iter()
        .map(|span| ports::OperationSpan {
            id: OperationId::new(span.operation_id.clone()),
            name: plate
                .operations
                .iter()
                .find(|operation| operation.id == span.operation_id)
                .map_or_else(String::new, |operation| operation.name.clone()),
            contacts: reports_contacts(plate, &span.operation_id),
            first_line: line(span.start_line),
            last_line: line(span.end_line),
            settings: settings.get(&span.operation_id).map(|value| ports::OperationSettings {
                spindle: value.spindle,
                feed: value.feed,
                vacuum: value.vacuum,
                spindle_air: value.spindle_air,
            }),
        })
        .collect();
    // An index into `spans`, which hold at most as many operations as a setup has.
    let index_of = |id: &str| {
        compiled.spans.iter().position(|span| span.operation_id == id).and_then(|at| u16::try_from(at).ok())
    };
    // A section of an operation without a span (none the compiler makes) is left out.
    let sections: Vec<ports::SectionSpan> = compiled
        .sections
        .iter()
        .filter_map(|section| {
            Some(ports::SectionSpan {
                id: section.id.clone(),
                name: section.section.name.clone(),
                kind: section_kind(section.section.kind),
                // The T word's value: a non-integral one names no tool.
                tool: section
                    .section
                    .tool
                    .filter(|tool| tool.fract() == 0.0 && tool.is_finite())
                    .map(|tool| tool as i64),
                operation: index_of(&section.operation_id)?,
                first_line: line(section.section.start_line),
                last_line: line(section.section.end_line),
            })
        })
        .collect();
    let pause_points: Vec<ports::PausePoint> = compiled
        .pause_points
        .iter()
        .filter_map(|point| {
            Some(ports::PausePoint {
                line: line(point.line),
                operation: index_of(&point.operation_id)?,
                reason: pause_reason(point.reason),
            })
        })
        .collect();
    // Spans are in line order and do not overlap; a move outside every span (the program's own
    // header and end) takes the nearest operation before it, else the first.
    let mut at = 0;
    let operation: Arc<[u16]> = if compiled.spans.is_empty() {
        Arc::from(Vec::new())
    } else {
        segments
            .iter()
            .map(|segment| {
                while at + 1 < compiled.spans.len() && segment.line >= compiled.spans[at + 1].start_line {
                    at += 1;
                }
                u16::try_from(at).unwrap_or(u16::MAX)
            })
            .collect()
    };
    (operation, spans.into(), sections.into(), pause_points.into())
}

/// The paths of the setup's operations whose toolpath has parts (PCB operations), and which of
/// them each suppresses.
fn parts(plate: &Setup) -> Arc<[OperationParts]> {
    let Some(kit) = definition_for_setup(plate) else { return Arc::from([]) };
    plate
        .operations
        .iter()
        .filter_map(|operation| {
            let found = suppressed_parts(operation, &kit.tool_numbers)?;
            Some(OperationParts {
                operation: OperationId::new(operation.id.clone()),
                points: found.parts.iter().map(part_point).collect(),
                centers: found.parts.iter().map(|part| part.center).collect(),
                suppressed: found.parts.iter().map(|part| found.matched.contains(&part.index)).collect(),
                unmatched: found.unmatched,
                bounds: found.parts.iter().map(|part| [part.min, part.max]).collect(),
                cuts: found.parts.iter().map(|part| Arc::from(part.cuts.as_slice())).collect(),
            })
        })
        .collect()
}
