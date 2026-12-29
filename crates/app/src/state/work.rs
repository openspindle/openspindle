//! The background work under way, by what it is about: one piece of work at a time each, with
//! the command that asked for it and what it is doing now. Availability reads it (a command whose
//! work is under way is pending, or refused when another command started it) and present shows
//! it where its result will show.

use openspindle_ports::Reason;

use crate::command::Command;

/// What a piece of background work is about.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Work {
    /// The project is opened from its file.
    OpenProject,
    /// The project is saved to its file.
    SaveProject,
    /// NC programs are read, posted or planned to be imported (Import…, a drop, a send from
    /// Autodesk Fusion).
    Import,
    /// The paired Autodesk Fusion add-in is asked to send a design's setups (a Home tile).
    FusionSendDocument,
    /// The designs of Autodesk Fusion's active project are listed.
    FusionDocuments,
    /// A pairing code is checked with the Autodesk Fusion add-in.
    FusionPair,
    /// The Models library is listed.
    ListModels,
}

/// A piece of background work under way.
#[derive(Clone, Debug, PartialEq)]
pub struct Underway {
    pub work: Work,
    /// The command that asked for it; None for work the app started itself.
    pub command: Option<Command>,
    /// What it is doing now, as its place says it: "Reading NC programs…".
    pub doing: Reason,
}

/// Every piece of background work under way.
#[derive(Clone, Debug, Default)]
pub struct WorkView {
    underway: Vec<Underway>,
}

impl WorkView {
    /// The work about `work`, while it is under way.
    pub fn get(&self, work: &Work) -> Option<&Underway> {
        self.underway.iter().find(|underway| &underway.work == work)
    }

    /// Whether work about `work` is under way.
    pub fn is(&self, work: &Work) -> bool {
        self.get(work).is_some()
    }

    /// The first of `works` under way, in their order.
    pub fn first(&self, works: &[Work]) -> Option<&Underway> {
        works.iter().find_map(|work| self.get(work))
    }

    pub fn iter(&self) -> impl Iterator<Item = &Underway> {
        self.underway.iter()
    }

    /// Starts `work` for `command`, doing `doing`. Work already about it goes on as this, for the
    /// command that asked for it unless `command` is another.
    pub(crate) fn start(&mut self, work: Work, command: Option<Command>, doing: impl Into<Reason>) {
        let before = self.underway.iter().position(|underway| underway.work == work);
        let command = match before.map(|index| self.underway.remove(index)) {
            Some(before) => command.or(before.command),
            None => command,
        };
        self.underway.push(Underway { work, command, doing: doing.into() });
    }

    /// Says what `work` is doing now, while it is under way.
    pub(crate) fn doing(&mut self, work: &Work, doing: impl Into<Reason>) {
        if let Some(underway) = self.underway.iter_mut().find(|underway| &underway.work == work) {
            underway.doing = doing.into();
        }
    }

    /// `work` has ended.
    pub(crate) fn end(&mut self, work: &Work) {
        self.underway.retain(|underway| &underway.work != work);
    }
}
