//! The setup tree's view models (P16): the tree (the project, its Setups, each with its models
//! and stock, its operations with their toolpaths, groups and paths, and its Coordinates, every
//! row a tree node as every tree has them), Add Program while there is no setup, and the
//! selection bar.
//!
//! Every row has a stable row id (`setup:…`, `operation:…`, as the tree names them): the ui
//! keeps its open state by it, and a reveal names the row and the rows it lies under.
//!
//! A search shows a row when it, or something under it, matches, and everything under a row that
//! matches by its own words; each row's `shown` says which. Without a search every row shows.

use openspindle_app::Command;
use openspindle_ports::{Edit, Group, SetupId};

use super::{ActionVm, TreeVm};

/// The setup tree, Add Program, and what acts on the sections selected in it.
#[derive(Clone, Debug, PartialEq)]
pub struct SetupTreeVm {
    /// The search ("Search") and the project, named as its tab is: the tree's root, with its
    /// Setups under it.
    pub tree: TreeVm,
    /// "Add Program", when there is no setup.
    pub add_program: Option<ActionVm>,
    /// Two or more sections selected: Group and Clear.
    pub selection_bar: Option<SelectionBarVm>,
}

/// Where a group's new name goes: the setup's groups, with it renamed.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct GroupTarget {
    pub(crate) setup: SetupId,
    pub(crate) group: String,
    pub(crate) groups: Vec<Group>,
}

impl GroupTarget {
    pub(crate) fn command(&self, name: &str) -> Command {
        let groups = self
            .groups
            .iter()
            .map(|group| match group.id == self.group {
                true => Group { name: name.to_owned(), ..group.clone() },
                false => group.clone(),
            })
            .collect();
        Command::Edit(Edit::GroupsSet { setup: self.setup.clone(), groups })
    }
}

/// What acts on the sections selected in the tree.
#[derive(Clone, Debug, PartialEq)]
pub struct SelectionBarVm {
    /// "2 selected".
    pub count: String,
    /// "Group" (`Folder`): groups adjacent, ungrouped sections of one operation ("Group the
    /// selected sections"), then they are no longer selected; refused otherwise ("Select
    /// adjacent, ungrouped sections of one operation").
    pub group: ActionVm,
    /// "Clear": the sections are no longer selected.
    pub clear: ActionVm,
}
