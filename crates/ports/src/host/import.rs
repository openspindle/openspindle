//! Importing NC and Fusion files into setups: the plan, the questions it asks (which setup,
//! split by toolpath), and the answers.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::host::{FusionModel, FusionProgram};
use crate::project::{Edit, SetupId};

/// A file to import: its name and its bytes, and the Autodesk Fusion program it was posted from,
/// which the operations made of it keep as their origin (Update from Fusion), with its setup
/// model, which becomes its setup's part, and the sidecar OpenSpindle's Fusion post wrote with it.
#[derive(Clone, PartialEq)]
pub struct ImportFile {
    pub name: String,
    pub bytes: Arc<[u8]>,
    pub fusion: Option<FusionProgram>,
    pub model: Option<FusionModel>,
    /// What OpenSpindle's cascading Fusion post wrote of the program's setup beside its NC, its
    /// markers one a line: sent with a posted program, or found for a dropped file
    /// (`FusionPort::sidecar`). Read as if it ended the NC, never merged into it.
    pub sidecar: Option<Arc<str>>,
}

impl std::fmt::Debug for ImportFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ImportFile")
            .field("name", &self.name)
            .field("bytes", &self.bytes.len())
            .field("fusion", &self.fusion)
            .field("model", &self.model.as_ref().map(|model| model.meshes.len()))
            .field("sidecar", &self.sidecar.as_ref().map(|sidecar| sidecar.len()))
            .finish()
    }
}

/// Where an import's programs go: files into a new setup, or a setup sent from Autodesk Fusion.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ImportTarget {
    #[default]
    Setups,
    /// A Fusion setup sent with Send to OpenSpindle: the import's file is the send's program,
    /// split by toolpath, into the setup it was sent to before (whose operations of it it
    /// updates) or into a new setup; a send of several setups has a file (and a setup) each.
    FusionSetup,
}

/// One choice of a question.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportOption {
    pub id: String,
    pub label: String,
    /// A line under the label ("One operation.").
    #[serde(default)]
    pub description: Option<String>,
}

/// Which question an import asks: about an issue its programs have, by the rule that finds it,
/// asked once for the programs that have it alike, named by the first of them (its place among
/// the plan's programs); `plan` the plan it is of among several planned together, None for one.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ImportQuestionId {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<usize>,
    pub program: usize,
    pub rule: String,
}

/// A question the plan asks before it goes on, such as how to resolve an issue of a program.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportQuestion {
    pub id: ImportQuestionId,
    pub label: String,
    pub options: Vec<ImportOption>,
    /// The option chosen unless the user chooses another.
    pub default: Option<String>,
    /// What an issue's question is about, with where it is ("Line 12 of 1002_top.cnc.").
    #[serde(default)]
    pub problem: Option<String>,
    /// What resolves the issue.
    #[serde(default)]
    pub suggestion: Option<String>,
}

/// What the plan does with one file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportStep {
    pub file: String,
    /// What it becomes ("A new setup", "An operation of Setup 2").
    pub label: String,
    /// The setup it goes to, when it is one the project has.
    pub setup: Option<SetupId>,
    /// Why it is left out; None when it is imported.
    pub skipped: Option<String>,
}

/// What the planner keeps of a plan to apply it: opaque to everyone else. Equal only to itself.
#[derive(Clone)]
pub struct ImportToken(pub Arc<dyn std::any::Any + Send + Sync>);

impl std::fmt::Debug for ImportToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ImportToken")
    }
}

impl PartialEq for ImportToken {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// An import's plan: the steps, and the questions to answer first. Opaque beyond these: the
/// planner keeps what it needs to apply it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ImportPlan {
    pub steps: Vec<ImportStep>,
    pub questions: Vec<ImportQuestion>,
    #[serde(skip)]
    pub token: Option<ImportToken>,
}

/// What applying an import does: its edits, applied as one batch; the setup to select then,
/// unless it is selected already; what to say once it is applied ("Added 2 operations."); and
/// the files it could not use, in sentences, said with that or after a refusal.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ImportApplied {
    pub edits: Vec<Edit>,
    pub select: Option<SetupId>,
    pub success: Option<String>,
    pub problems: Option<String>,
}

/// The option the user chose for a question.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportAnswer {
    pub question: ImportQuestionId,
    pub option: String,
}
