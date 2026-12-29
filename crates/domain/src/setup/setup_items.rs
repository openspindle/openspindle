//! The occurrences on a setup's machine that draw something: the machine's bed, each occurrence of a model on
//! it that draws something, and the stock.

use super::setup::Setup;
use crate::machines::catalog::definition_for_setup;
use crate::machines::definition::MachineDefinition;
use crate::models::composition::{Assembly, NodeRef, Occurrence, Resolved};

/// What the occurrences on a setup's machine are read from: a setup's assembly, where its composition puts
/// everything (`Setup::resolved`), and the machine definition of its machine (None for a machine no machine definition has).
#[derive(Debug, Clone)]
pub struct AssemblySubject<'a> {
    pub assembly: &'a Assembly,
    pub resolved: Resolved,
    pub definition: Option<&'static MachineDefinition>,
}

impl<'a> From<&'a Setup> for AssemblySubject<'a> {
    fn from(plate: &'a Setup) -> Self {
        Self {
            assembly: &plate.assembly,
            resolved: plate.resolved(),
            definition: definition_for_setup(plate),
        }
    }
}

impl AssemblySubject<'_> {
    /// Its machine's table, whose frame is the table's coordinates; None on a machine no machine definition has.
    pub fn table(&self) -> Option<NodeRef> {
        self.definition.map(MachineDefinition::table)
    }
}

impl<'a> From<&AssemblySubject<'a>> for AssemblySubject<'a> {
    fn from(subject: &AssemblySubject<'a>) -> Self {
        subject.clone()
    }
}

/// An occurrence on a setup's machine that draws something: the node its own points and bodies are at
/// and below (the machine's bed, for the machine's occurrence; an occurrence's root), and the name it is shown
/// by.
#[derive(Debug, Clone, PartialEq)]
pub struct DrawnUse {
    pub root: NodeRef,
    pub name: String,
}

/// Whether an occurrence draws anything where it is.
fn draws(subject: &AssemblySubject<'_>, member: &Occurrence) -> bool {
    subject.resolved.nodes().iter().any(|node| node.node.occurrence == member.id && node.mesh.is_some())
}

/// The occurrences on the setup's machine that draw something, from the bed up: the machine's bed (none
/// on a machine no machine definition has), each unsuppressed occurrence but those the setup's roles name, in the order the
/// setup has them, and the stock.
pub fn drawn_uses<'a>(subject: impl Into<AssemblySubject<'a>>) -> Vec<DrawnUse> {
    let subject = subject.into();
    let resolved = &subject.resolved;
    let mut uses: Vec<DrawnUse> = subject
        .definition
        .and_then(|kit| {
            let bed = kit.bed();
            let name = resolved.node(&bed).ok()?.name.clone();
            Some(DrawnUse { root: bed, name })
        })
        .into_iter()
        .collect();
    let own = |member: &&Occurrence| !subject.assembly.has_role(&member.id);
    for member in subject.assembly.occurrences().into_iter().filter(own).filter(|member| !member.suppressed) {
        if draws(&subject, member) {
            uses.push(DrawnUse { root: NodeRef::root(&member.id), name: member.name.clone() });
        }
    }
    if let Some(stock) = subject.assembly.stock_occurrence() {
        uses.push(DrawnUse { root: NodeRef::root(&stock.id), name: "Stock".to_owned() });
    }
    uses
}
