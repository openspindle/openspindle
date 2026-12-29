//! What a pick in the scene points at: one type for every pick id (`ScenePick`), and the table
//! that gives each of a scene's picks its id (`ScenePicks`), made from the outline and what the
//! setups' programs flag. An occurrence's solids share its pick, so that hovering or selecting any part
//! of a vise is the vise.

use std::collections::HashMap;

use openspindle_ports::composition::{NodeId, NodeRef};
use openspindle_ports::{ItemRef, Outline, SetupId};
use openspindle_scene::PickId;

use super::SceneSources;
use super::markers;
use super::nodes::drawn;

/// What a pick of the scene is of: an occurrence of a setup (its nodes' solids), a setup's toolpath or
/// one of its problem flags.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ScenePick {
    /// A node of the setup; its occurrence's solids all pick it.
    Node {
        setup: SetupId,
        node: NodeRef,
    },
    Toolpath {
        setup: SetupId,
    },
    /// A flag, by its index among the setup's (`markers::placed`).
    Flag {
        setup: SetupId,
        index: usize,
    },
}

impl ScenePick {
    /// The setup it is of.
    pub fn setup(&self) -> &SetupId {
        match self {
            Self::Node { setup, .. } | Self::Toolpath { setup } | Self::Flag { setup, .. } => setup,
        }
    }

    /// The occurrence `occurrence` of `setup`.
    pub fn of_use(setup: &SetupId, use_id: &str) -> Self {
        Self::Node { setup: setup.clone(), node: NodeRef::root(&NodeId::new(use_id)) }
    }

    /// The occurrence of `setup` it is a node of; None for a toolpath, a flag or another setup's.
    pub fn use_on(&self, setup: &SetupId) -> Option<&NodeId> {
        match self {
            Self::Node { setup: own, node } if own == setup => Some(&node.occurrence),
            _ => None,
        }
    }

    /// Whether it is the machine's, as `outline` has its setup: what everything stands on.
    pub fn is_machine(&self, outline: &Outline) -> bool {
        match self {
            Self::Node { setup, node } => {
                outline.setup(setup).is_some_and(|plate| plate.is_machine(&node.occurrence))
            }
            _ => false,
        }
    }

    /// What the selected item is in the scene; None for an item that is not drawn as a node.
    pub fn of_item(item: &ItemRef) -> Option<Self> {
        match item {
            ItemRef::Node { setup: plate, node } => {
                Some(Self::Node { setup: plate.clone(), node: node.clone() })
            }
            _ => None,
        }
    }
}

/// A scene's picks, each with its id in the scene (its place in the table).
#[derive(Debug, Default)]
pub struct ScenePicks {
    entries: Vec<ScenePick>,
    ids: HashMap<ScenePick, PickId>,
    /// The picks of the setups' machines.
    machines: Vec<ScenePick>,
}

impl ScenePicks {
    /// The picks of `outline`: each setup's occurrences that draw, its toolpath and each flag its
    /// program has.
    pub(super) fn of(outline: &Outline, flags: &[usize]) -> Self {
        let mut picks = Self::default();
        for (plate, flags) in outline.setups.iter().zip(flags) {
            for drawn in drawn(plate) {
                let pick = ScenePick::of_use(&plate.id, drawn.node.node.occurrence.as_str());
                if plate.is_machine(&drawn.node.node.occurrence) && !picks.machines.contains(&pick) {
                    picks.machines.push(pick.clone());
                }
                if !picks.ids.contains_key(&pick) {
                    picks.add(pick);
                }
            }
            picks.add(ScenePick::Toolpath { setup: plate.id.clone() });
            for index in 0..*flags {
                picks.add(ScenePick::Flag { setup: plate.id.clone(), index });
            }
        }
        picks
    }

    fn add(&mut self, pick: ScenePick) {
        self.ids.insert(pick.clone(), PickId(self.entries.len() as u64));
        self.entries.push(pick);
    }

    /// How many flags each setup has: what the picks were made from, besides the outline.
    pub(super) fn flags(outline: &Outline, sources: &dyn SceneSources) -> Vec<usize> {
        outline
            .setups
            .iter()
            .map(|plate| sources.toolpath(&plate.id).map_or(0, |data| markers::placed(data).count()))
            .collect()
    }

    /// Whether `pick` is a setup's machine's: what everything stands on.
    pub fn is_machine(&self, pick: &ScenePick) -> bool {
        self.machines.contains(pick)
    }

    /// The id of `pick` in the scene.
    pub fn id(&self, pick: &ScenePick) -> Option<PickId> {
        self.ids.get(pick).copied()
    }

    /// What the pick with id `id` is of.
    pub fn pick(&self, id: PickId) -> Option<&ScenePick> {
        self.entries.get(usize::try_from(id.0).ok()?)
    }

    /// Every pick with its id, in the table's order.
    pub fn iter(&self) -> impl Iterator<Item = (PickId, &ScenePick)> {
        self.entries.iter().enumerate().map(|(index, pick)| (PickId(index as u64), pick))
    }
}
