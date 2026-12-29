//! A setup's assembly: the occurrence of a machine model at its root, its other occurrences, which occurrences are
//! its work origin, its stock and its part (its roles, as a CAM setup names them), and the
//! machine it is set up for. Where an occurrence is comes from its relation alone, and so does what it
//! shows under (`Setup::parent`).

use openspindle_machine_contract::Invalid;
use serde::{Deserialize, Serialize};

use super::path::NodeId;
use super::use_::Occurrence;
use crate::primitives::{check, validate_entity_id};

/// The most occurrences a setup has, its machine's included.
pub const USE_LIMIT: usize = 128;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Assembly {
    /// The occurrence of a Machine model, the root: its frame is the machine's coordinates (MCS).
    pub machine: Occurrence,
    /// Its other occurrences, in the order they were added.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub occurrences: Vec<Occurrence>,
    /// The occurrence that is the work origin: its frame is the work coordinates (WCS).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wcs: Option<NodeId>,
    /// The occurrence that is the stock, which the program cuts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stock: Option<NodeId>,
    /// The occurrence that is the part, the model the program makes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<NodeId>,
    /// The machine it is set up for (its device's id), whose readings its machine occurrence has; None
    /// for none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_id: Option<String>,
}

impl Assembly {
    /// Every occurrence, the machine's first.
    pub fn occurrences(&self) -> Vec<&Occurrence> {
        std::iter::once(&self.machine).chain(&self.occurrences).collect()
    }

    /// An occurrence, by id.
    pub fn find(&self, id: &NodeId) -> Option<&Occurrence> {
        self.occurrences().into_iter().find(|member| member.id == *id)
    }

    /// An occurrence, by id, mutably.
    pub fn find_mut(&mut self, id: &NodeId) -> Option<&mut Occurrence> {
        match self.machine.id == *id {
            true => Some(&mut self.machine),
            false => self.occurrences.iter_mut().find(|member| member.id == *id),
        }
    }

    /// The setup without the occurrence `id` (never the machine), and that occurrence.
    pub fn remove(&mut self, id: &NodeId) -> Option<Occurrence> {
        let at = self.occurrences.iter().position(|member| member.id == *id)?;
        Some(self.occurrences.remove(at))
    }

    /// The occurrence `member` shows under: the one occurrence its relation names (`Relation::one_use`); the
    /// machine for the machine, for a relation that names several occurrences or one not in the setup,
    /// and where following them comes back round to it (a cycle, which the setup reports).
    pub fn parent(&self, member: &Occurrence) -> &NodeId {
        let named = |member: &Occurrence| {
            let id = member.relation.as_ref()?.one_occurrence()?;
            self.find(id).map(|found| &found.id)
        };
        let Some(parent) = named(member) else { return &self.machine.id };
        let mut at = parent;
        for _ in 0..self.occurrences.len() {
            if *at == member.id {
                return &self.machine.id;
            }
            match self.find(at).and_then(named) {
                Some(next) => at = next,
                None => return parent,
            }
        }
        &self.machine.id
    }

    /// Its work origin's occurrence.
    pub fn wcs_occurrence(&self) -> Option<&Occurrence> {
        self.find(self.wcs.as_ref()?)
    }

    /// Its stock's occurrence.
    pub fn stock_occurrence(&self) -> Option<&Occurrence> {
        self.find(self.stock.as_ref()?)
    }

    /// Its part's occurrence.
    pub fn part_occurrence(&self) -> Option<&Occurrence> {
        self.find(self.part.as_ref()?)
    }

    /// Whether a role names the occurrence: the machine, the work origin, the stock or the part.
    pub fn has_role(&self, id: &NodeId) -> bool {
        self.machine.id == *id
            || [&self.wcs, &self.stock, &self.part].into_iter().any(|role| role.as_ref() == Some(id))
    }

    /// It holds together: not too many occurrences, each valid, their ids unique, the machine alone
    /// without a relation, the work origin one of them, its device's id one.
    pub fn validate(&self) -> Result<(), Invalid> {
        let uses = self.occurrences();
        check(uses.len() <= USE_LIMIT, &format!("A setup has at most {USE_LIMIT} models."))?;
        for (index, member) in uses.iter().enumerate() {
            member.validate_own()?;
            check(!uses[..index].iter().any(|other| other.id == member.id), "Two models have the same id.")?;
            match (index, &member.relation) {
                (0, Some(_)) => return Err(Invalid::new("The machine is where everything else is placed.")),
                (0, None) => {}
                (_, None) => return Err(Invalid::new(format!("\"{}\" is not placed.", member.name))),
                (_, Some(_)) => {}
            }
        }
        let roles = [(&self.wcs, "work origin"), (&self.stock, "stock"), (&self.part, "part")];
        for (role, name) in roles {
            if let Some(id) = role {
                check(
                    uses.iter().any(|member| member.id == *id),
                    &format!("The {name} is not in the setup."),
                )?;
            }
        }
        self.device_id.as_deref().map_or(Ok(()), validate_entity_id)
    }
}
