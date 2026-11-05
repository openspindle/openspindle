//! Each operation source kind: how it becomes NC, its phase, and whether a lone operation may be
//! emitted byte-for-byte.

use crate::compile::generation::{ProbeAt, ProbingSupport, Unplannable};
use crate::compile::nc_unit::NcPolicy;
use crate::compile::toolpath_bounds::setup_machining;
use crate::machines::definition::MachineDefinition;
use crate::probing::bound_probe::bound_probe;
use crate::probing::placement::ProbePlacement;
use crate::probing::strategies::{generate_probing, method_for};
use crate::probing::strategy::StrategyContext;
use crate::setup::setup::Setup;
use crate::tools::tool::Tool;

use super::kept_nc::{FILE_KIND, PCB_KIND};
use super::operation::{Operation, OperationSource, Phase, ProbingSource, SourceKind};

// Files and PCB resolve with the machine definition alone (`kept_nc_context`), as design rules read them too.
pub use super::kept_nc::kept_nc_context;

/// The NC an operation contributes and what that NC may contain.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedNc {
    pub nc: String,
    pub policy: NcPolicy,
    /// 1-based lines of `nc` where the program pauses for a review.
    pub review_lines: Vec<usize>,
}

/// What resolving an operation reads besides the operation and its setup: the machine definition of the
/// setup's machine, and the library `tools` that the setup's tool table refers to.
#[derive(Clone, Copy)]
pub struct ResolveContext<'a> {
    pub definition: &'a MachineDefinition,
    pub tools: &'a [Tool],
}

/// Strategy per operation source kind: how it becomes NC, its phase, and whether a lone
/// operation may be emitted byte-for-byte. New kinds register here. Kinds resolve with the machine definition
/// of the setup's machine (`definition_for_setup`) and the tool library (`ResolveContext`): a probing
/// operation's method writes its NC on the machine with the probe the setup's table holds for
/// it. The operation and run rules check an operation while editing and before Run.
///
/// Its functions take an operation of its own kind (`kind_of`); given another, they answer as
/// for nothing to resolve.
pub struct OperationKind {
    pub kind: SourceKind,
    pub label: &'static str,
    pub verbatim: bool,
    /// Its NC is generated from its parameters and the setup rather than kept: what a saved
    /// project attaches documents the NC when it was saved, and opening generates it anew.
    pub generated: bool,
    pub phase: fn(&Operation) -> Phase,
    /// The tool numbers its NC selects, known without resolving it; None where only the NC says
    /// (`local_tools`). Binding keeps them while the NC does not resolve, as a probing
    /// operation's does until its probe is in the setup's table.
    pub tools: Option<KnownTools>,
    pub resolve: Resolve,
}

/// The tool numbers an operation's NC selects, as its kind knows them.
pub type KnownTools = fn(&Operation) -> Vec<Option<i64>>;

/// How a kind resolves an operation of its own on its setup.
/// An operation's NC, or why it has none.
pub type Resolution = Result<ResolvedNc, Unplannable>;

pub type Resolve = fn(&Operation, &Setup, &ResolveContext<'_>) -> Resolution;

/// How a probing operation's machine falls short of its strategy, where it has no method for it
/// (`method_for`): it does not probe, or has no method for the strategy.
fn unsupported(operation: &Operation, kit: &MachineDefinition) -> Unplannable {
    let support = match kit.probing {
        Some(_) => ProbingSupport::Strategy,
        None => ProbingSupport::NoProbing,
    };
    Unplannable::ProbingUnsupported { operation_id: operation.id.clone(), machine: kit.name, support }
}

/// Probing operations: a setup operation whose NC the method that performs its strategy on the
/// setup's machine writes (`method_for`), and is kept verbatim, with the probe the setup's table
/// holds in the number the operation selects. Without such a method it does not resolve
/// (`probing-unsupported`), nor without a probe the method runs with there (`probing-probe`,
/// also where the method refuses that tool); an operation whose NC the method does not generate
/// reports its first issue (`probing-invalid`).
fn resolve_probing(operation: &Operation, plate: &Setup, context: &ResolveContext<'_>) -> Resolution {
    let OperationSource::Probing(source) = &operation.source else {
        return Err(not_of_kind(operation));
    };
    let kit = context.definition;
    let machine = kit.probing.as_ref();
    let found =
        machine.and_then(|machine| method_for(source, machine, Some(plate)).map(|method| (machine, method)));
    let Some((machine, method)) = found else {
        return Err(unsupported(operation, kit));
    };
    let probe = match bound_probe(operation, plate, context.tools, method, machine, kit.name) {
        Ok(probe) => probe,
        Err(failure) => {
            let at = match failure.tool_number {
                None => ProbeAt::Operation,
                Some(number) => ProbeAt::Entry(Some(number)),
            };
            return Err(Unplannable::ProbingProbe {
                operation_id: operation.id.clone(),
                reason: failure.message,
                at,
            });
        }
    };
    // The entry the operation's binding maps its probe number to, which holds the probe.
    let table = operation
        .tools
        .iter()
        .find(|binding| binding.local == Some(source.probe()))
        .and_then(|binding| binding.setup);
    if let Some(refused) = method.refuses(&probe.tool, table) {
        return Err(Unplannable::ProbingProbe {
            operation_id: operation.id.clone(),
            reason: refused,
            at: ProbeAt::Entry(table),
        });
    }
    let machining = setup_machining(plate, kit);
    let generated = generate_probing(
        method,
        source,
        StrategyContext { setup: plate, probe: &probe, machine, machining: &machining },
    );
    let program = match generated {
        Some(Ok(program)) => program,
        other => {
            let reason = other
                .and_then(|generated| generated.err())
                .and_then(|issues| issues.into_iter().next())
                .map(|issue| issue.message);
            return Err(Unplannable::ProbingInvalid { operation_id: operation.id.clone(), reason });
        }
    };
    Ok(ResolvedNc {
        nc: program.nc,
        policy: NcPolicy {
            probing: Some(source.task()),
            // Only a grid clears earlier height compensation before it travels to its anchor.
            anchored_probing: matches!(
                source,
                ProbingSource::Grid(grid) if matches!(grid.params.placement, ProbePlacement::Anchor { .. })
            ),
        },
        review_lines: program.review_line.into_iter().collect(),
    })
}

/// What a kind's `resolve` says of an operation of another kind, which `kind_of` never hands it.
pub(crate) fn not_of_kind(operation: &Operation) -> Unplannable {
    Unplannable::NotOfKind { operation_id: operation.id.clone() }
}

pub static PROBING_KIND: OperationKind = OperationKind {
    kind: SourceKind::Probing,
    label: "Probing",
    verbatim: true,
    generated: true,
    phase: |_| Phase::Setup,
    tools: Some(|operation| match &operation.source {
        OperationSource::Probing(source) => vec![Some(source.probe())],
        _ => Vec::new(),
    }),
    resolve: resolve_probing,
};

/// Every kind, by its source kind: file, PCB and probing.
pub static OPERATION_KINDS: [&OperationKind; 3] = [&FILE_KIND, &PCB_KIND, &PROBING_KIND];

/// The kind of a source kind.
pub fn operation_kind(kind: SourceKind) -> &'static OperationKind {
    match kind {
        SourceKind::File => &FILE_KIND,
        SourceKind::Pcb => &PCB_KIND,
        SourceKind::Probing => &PROBING_KIND,
    }
}

/// The kind of an operation, by its source.
pub fn kind_of(operation: &Operation) -> &'static OperationKind {
    operation_kind(operation.source.kind())
}

/// The NC an operation contributes, resolved with its setup's machine and the tool library.
pub fn resolve_operation(operation: &Operation, plate: &Setup, context: &ResolveContext<'_>) -> Resolution {
    (kind_of(operation).resolve)(operation, plate, context)
}

pub fn operation_phase(operation: &Operation) -> Phase {
    (kind_of(operation).phase)(operation)
}
