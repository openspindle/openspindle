//! The link with Autodesk Fusion, as its port last said, and the work under way with it.

use std::collections::HashMap;
use std::path::PathBuf;

use openspindle_ports::host::{FusionDocument, FusionFixtureSendRequest, FusionSendRequest, FusionStatus};
use openspindle_ports::{Reason, WorkspaceDoc};

/// Which project a Fusion setup sent with Send to OpenSpindle goes to, as the confirm words it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SendCase {
    /// The open project holds the Fusion document's setups, or is the project it links: it is
    /// updated. Its file; None for a project not saved yet.
    UpdateOpen { path: Option<PathBuf> },
    /// The linked project is a saved one elsewhere: it is opened, then updated.
    OpenAndUpdate { path: PathBuf },
    /// No link, or one to a file that is no project: a new project, saved where the user says.
    New,
}

/// How far a send has got.
#[derive(Clone, Debug)]
pub enum SendPhase {
    /// Waiting for the user's answer in the confirm.
    Confirming,
    /// Confirmed: which project it goes to is being checked again.
    Checking,
    /// The linked project replaces the open one, when the user lets it (unsaved changes).
    Opening { path: PathBuf, before: WorkspaceDoc },
    /// A new project replaces the open one, when the user lets it.
    Creating { before: WorkspaceDoc },
    /// The setup is posted, planned and imported.
    Importing,
}

/// A Fusion setup sent with Send to OpenSpindle, on its way in.
#[derive(Clone, Debug)]
pub struct FusionSendFlow {
    pub request: FusionSendRequest,
    pub case: SendCase,
    pub phase: SendPhase,
}

impl FusionSendFlow {
    /// The send from Fusion has expired: only a confirmed one goes on after that.
    pub fn expired(&self, now_ms: u64) -> bool {
        self.request.expires_at <= now_ms
    }
}

/// A Fusion design sent with Send Fixture to OpenSpindle, on its way into the Models library.
#[derive(Clone, Debug)]
pub struct FusionFixtureFlow {
    pub request: FusionFixtureSendRequest,
    /// The user's own model of the same name, which it updates; None adds one.
    pub existing: Option<String>,
    /// Confirmed: its parts are being read from Fusion and kept in the Models library.
    pub taking: bool,
}

impl FusionFixtureFlow {
    pub fn expired(&self, now_ms: u64) -> bool {
        self.request.expires_at <= now_ms
    }
}

#[derive(Clone, Debug, Default)]
pub struct FusionView {
    pub status: FusionStatus,
    /// The designs of Fusion's active project, open or not, once listed (Home's Fusion row).
    pub documents: Option<Vec<FusionDocument>>,
    /// The designs are listed once the add-in has sent a design's setups: it takes one request
    /// at a time.
    pub documents_wanted: bool,
    /// Why listing the designs failed.
    pub error: Option<Reason>,
    /// The pairing request is being dismissed.
    pub cancelling: bool,
    /// Why the last pairing attempt failed ("That code is incorrect…").
    pub pairing_error: Option<String>,
    /// The pairing request showing was opened over the Fusion dialog, which it goes back to.
    pub return_to_dialog: bool,
    /// A Fusion setup sent with Send to OpenSpindle, confirmed by the add-in, on its way in.
    pub send: Option<FusionSendFlow>,
    /// The setups Update from Fusion asked the add-in to send again (their document's id and the
    /// setup's): a send of one of them to the open project is taken without asking.
    pub resend: Vec<(Option<String>, i64)>,
    /// A send heard of while the app was not paired: asked for once it is.
    pub send_waiting: Option<String>,
    /// The send being confirmed with the add-in now.
    pub send_verifying: Option<String>,
    /// A Fusion design sent with Send Fixture to OpenSpindle, confirmed by the add-in, on its way
    /// into the Models library.
    pub fixture_send: Option<FusionFixtureFlow>,
    /// The projects sends went to this session, by Fusion document id: what a document that does
    /// not keep its link yet (not saved in Fusion) goes to.
    pub send_links: HashMap<String, PathBuf>,
    /// OpenSpindle's add-in in Fusion's add-ins folder, as the host last found it (looked for
    /// each time the Fusion dialog opens); None until it has looked.
    pub add_in: Option<openspindle_ports::host::FusionAddIn>,
    /// The add-in was installed this run: Fusion loads it once it restarts.
    pub add_in_installed: bool,
}
