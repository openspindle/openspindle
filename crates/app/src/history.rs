//! Undo and Redo over immutable states.

use std::collections::{BTreeMap, VecDeque};
use std::fmt;
use std::sync::Arc;
use std::time::{Duration, Instant};

use openspindle_ports::WorkspaceDoc;
use openspindle_ports::composition::Model;
use openspindle_ports::host::MaterialLibrary;
use serde::{Deserialize, Serialize};

use crate::policy::Origin;

/// A state a history keeps: cloning shares it, and `is` tells whether two are the same value
/// (identity, not equality).
pub trait Memento: Clone {
    fn is(&self, other: &Self) -> bool;
}

impl Memento for WorkspaceDoc {
    fn is(&self, other: &Self) -> bool {
        self.same(other)
    }
}

/// What Undo and Redo restore: the project, and what of this computer's libraries edits change
/// (the user's own models, the Materials library).
#[derive(Clone, Debug)]
pub struct Undoable {
    pub doc: WorkspaceDoc,
    pub libraries: Arc<UndoLibraries>,
}

/// The libraries' part of what Undo and Redo restore, as edits left them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UndoLibraries {
    /// The user's own models edits changed, by id, each as it was.
    pub models: BTreeMap<String, Arc<Model>>,
    /// The Materials library, once an edit changed it.
    pub materials: Option<Arc<MaterialLibrary>>,
}

impl Memento for Undoable {
    fn is(&self, other: &Self) -> bool {
        self.doc.same(&other.doc) && Arc::ptr_eq(&self.libraries, &other.libraries)
    }
}

/// A step of a history.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct StepId(pub u64);

/// What a step is, for an undo or redo label.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct StepInfo {
    pub id: StepId,
    /// The edit's label, such as "Rename setup".
    pub label: String,
    /// Who made it.
    pub origin: Origin,
}

/// How many steps a history keeps unless told otherwise.
pub const DEPTH: usize = 200;
/// How soon after an edit one with the same key merges into its step, unless told otherwise.
pub const MERGE_WINDOW: Duration = Duration::from_millis(1000);
/// How many changes that are not edits a history keeps for replaying at most.
const CHANGES: usize = 1000;

type Same<S> = Box<dyn Fn(&S, &S) -> bool + Send + Sync>;
type Apply<S> = Box<dyn Fn(&S) -> S + Send + Sync>;

struct Step<S> {
    id: StepId,
    before: S,
    after: S,
    /// Edits with this key merge into the step while they follow each other quickly.
    key: Option<String>,
    label: String,
    /// Edits merge only with steps of the same origin.
    origin: Origin,
    /// The last change noted when the step began, and when its latest edit came.
    start_seq: u64,
    end_seq: u64,
    edited_at: Instant,
}

impl<S> Step<S> {
    fn info(&self) -> StepInfo {
        StepInfo { id: self.id, label: self.label.clone(), origin: self.origin.clone() }
    }
}

/// A change that is not an edit, from the state it was made on to the one it made.
struct Change<S> {
    seq: u64,
    from: S,
    to: S,
    apply: Apply<S>,
}

/// Undo and Redo over immutable states. An edit is recorded as the states before and after it,
/// which share everything it did not change, so a step costs little. An edit with the same key
/// as the one before, within the merge window of it, merges into its step, so typing a name is
/// one step; any other edit, an undo or a redo starts a new step. A new edit drops the steps
/// undone.
///
/// Changes that are not edits (the selection) are noted instead, and outlast undo and redo:
/// restoring a step's state replays the changes noted after it. A change replayed on the state
/// it was made on gives the state it gave then, so a restored state keeps the identity of what
/// it shares with the one it was.
pub struct History<S> {
    same: Same<S>,
    depth: usize,
    merge_window: Duration,
    steps: VecDeque<Step<S>>,
    /// Steps undone, the next to redo last.
    undone: Vec<Step<S>>,
    changes: VecDeque<Change<S>>,
    seq: u64,
    next_id: u64,
    /// Whether the latest step still takes edits with its key.
    open: bool,
}

impl<S> fmt::Debug for History<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("History")
            .field("steps", &self.steps.len())
            .field("undone", &self.undone.len())
            .field("changes", &self.changes.len())
            .finish_non_exhaustive()
    }
}

impl<S: Memento> History<S> {
    /// A history whose edits are no step when `same(before, after)`: they leave everything an
    /// undo restores as it was.
    pub fn new(same: impl Fn(&S, &S) -> bool + Send + Sync + 'static) -> Self {
        Self::with_limits(same, DEPTH, MERGE_WINDOW)
    }

    pub fn with_limits(
        same: impl Fn(&S, &S) -> bool + Send + Sync + 'static,
        depth: usize,
        merge_window: Duration,
    ) -> Self {
        Self {
            same: Box::new(same),
            depth: depth.max(1),
            merge_window,
            steps: VecDeque::new(),
            undone: Vec::new(),
            changes: VecDeque::new(),
            seq: 0,
            next_id: 1,
            open: false,
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.steps.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.undone.is_empty()
    }

    /// The step Undo undoes next.
    pub fn latest_step(&self) -> Option<StepId> {
        self.steps.back().map(|step| step.id)
    }

    /// The step Undo undoes next, with its label and origin.
    pub fn undo_step(&self) -> Option<StepInfo> {
        self.steps.back().map(Step::info)
    }

    /// The step Redo redoes next, with its label and origin.
    pub fn redo_step(&self) -> Option<StepInfo> {
        self.undone.last().map(Step::info)
    }

    /// Whether `step` can still be undone, at once or after the steps that followed it.
    pub fn holds(&self, step: StepId) -> bool {
        self.steps.iter().any(|item| item.id == step)
    }

    /// Records an edit from `before` to `after`, labelled `label`, made by `origin` at `now`: the
    /// step that holds it. None when it changes nothing an undo would restore (then it is no
    /// step, and the steps undone stay), or when it brought its step back where it began.
    pub fn record(
        &mut self,
        before: S,
        after: S,
        key: Option<String>,
        edit: (&str, &Origin),
        now: Instant,
    ) -> Option<StepId> {
        let (label, origin) = edit;
        if (self.same)(&before, &after) {
            return None;
        }
        self.undone.clear();
        let merge = match self.steps.back() {
            Some(last) => {
                self.open
                    && key.is_some()
                    && key == last.key
                    && *origin == last.origin
                    && now.saturating_duration_since(last.edited_at) <= self.merge_window
            }
            None => false,
        };
        if merge {
            let back_at_start = self.steps.back().is_some_and(|last| (self.same)(&last.before, &after));
            let mut held = None;
            if back_at_start {
                // Back where the step began, so there is nothing left to undo.
                self.steps.pop_back();
                self.open = false;
            } else if let Some(last) = self.steps.back_mut() {
                last.after = after;
                last.end_seq = self.seq;
                last.edited_at = now;
                held = Some(last.id);
            }
            self.settle();
            held
        } else {
            let id = StepId(self.next_id);
            self.next_id += 1;
            self.open = key.is_some();
            self.steps.push_back(Step {
                id,
                before,
                after,
                key,
                label: label.to_owned(),
                origin: origin.clone(),
                start_seq: self.seq,
                end_seq: self.seq,
                edited_at: now,
            });
            if self.steps.len() > self.depth {
                self.steps.pop_front();
            }
            self.settle();
            Some(id)
        }
    }

    /// Notes a change that is not an edit, from `before` to `after`: undo and redo replay it with
    /// `apply` on the states they restore.
    pub fn note(&mut self, before: S, after: S, apply: impl Fn(&S) -> S + Send + Sync + 'static) {
        self.seq += 1;
        if !self.steps.is_empty() || !self.undone.is_empty() {
            self.changes.push_back(Change { seq: self.seq, from: before, to: after, apply: Box::new(apply) });
            if self.changes.len() > CHANGES {
                self.changes.pop_front();
            }
        }
    }

    /// Undoes the latest step, or only `step` while it is the latest: the state to restore,
    /// which is the one before it with the changes noted since replayed.
    pub fn undo(&mut self, step: Option<StepId>) -> Option<S> {
        let latest = self.steps.back()?.id;
        if step.is_some_and(|step| step != latest) {
            return None;
        }
        let last = self.steps.pop_back()?;
        self.open = false;
        let state = self.replay(&last.before, last.start_seq);
        self.undone.push(last);
        self.settle();
        Some(state)
    }

    /// Redoes the step undone last: the state to restore.
    pub fn redo(&mut self) -> Option<S> {
        let next = self.undone.pop()?;
        self.open = false;
        let state = self.replay(&next.after, next.end_seq);
        self.steps.push_back(next);
        self.settle();
        Some(state)
    }

    /// Forgets every step, as when the state is replaced as a whole.
    pub fn clear(&mut self) {
        self.steps.clear();
        self.undone.clear();
        self.changes.clear();
        self.open = false;
        self.settle();
    }

    fn replay(&self, state: &S, since: u64) -> S {
        let mut replayed = state.clone();
        for change in self.changes.iter().filter(|change| change.seq > since) {
            replayed = if change.from.is(&replayed) { change.to.clone() } else { (change.apply)(&replayed) };
        }
        replayed
    }

    /// Forgets the changes no undo or redo replays any more.
    fn settle(&mut self) {
        let oldest = self
            .steps
            .front()
            .map(|step| step.start_seq)
            .or_else(|| self.undone.last().map(|step| step.end_seq))
            .unwrap_or(self.seq);
        while self.changes.front().is_some_and(|change| change.seq <= oldest) {
            self.changes.pop_front();
        }
    }
}
