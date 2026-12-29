//! The import wizard's view model: the import under way, then the plan's questions, one at a
//! time, each with its choices.

use super::{ActionVm, ChoiceActionVm, LoadVm};

/// The Import dialog.
#[derive(Clone, Debug, PartialEq)]
pub struct ImportVm {
    /// "Import 1002_top.cnc", "Import 2 programs", "Update …".
    pub title: String,
    /// The import under way, why it failed, or the plan's questions.
    pub questions: LoadVm<Vec<ImportQuestionVm>>,
    /// "Previous".
    pub previous: &'static str,
    /// "Next".
    pub next: &'static str,
    /// Import (or Update) with the answers: the last question's button.
    pub submit: ActionVm,
    /// Leaves without importing (the close button, Escape).
    pub close: ActionVm,
}

/// One question: its title, what an issue's question is about, and the choices.
#[derive(Clone, Debug, PartialEq)]
pub struct ImportQuestionVm {
    pub id: openspindle_ports::host::ImportQuestionId,
    pub title: String,
    pub problem: Option<String>,
    pub suggestion: Option<String>,
    pub choices: Vec<ImportChoiceVm>,
}

/// A choice: the line under it, and choosing it (its label) and whether it is the answer.
#[derive(Clone, Debug, PartialEq)]
pub struct ImportChoiceVm {
    pub id: String,
    pub description: Option<String>,
    pub choice: ChoiceActionVm,
}
