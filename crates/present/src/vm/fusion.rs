//! The Autodesk Fusion dialog's view model: setting up the connection, or the pairing request's
//! code.

use openspindle_app::{Command, ImportCmd};

use super::{ActionVm, AlertVm, Availability, EmptyVm, HeaderVm, InstallRowVm, Submit, SubmitVm};

/// The Autodesk Fusion dialog.
#[derive(Clone, Debug, PartialEq)]
pub struct FusionVm {
    pub header: HeaderVm,
    pub face: FusionFaceVm,
    /// What closing it does: Close, or Cancel on a pairing request.
    pub close: ActionVm,
}

/// What the dialog shows.
#[derive(Clone, Debug, PartialEq)]
pub enum FusionFaceVm {
    /// Not connected: the add-in's install, how to connect and why the app cannot listen.
    Setup(Box<FusionSetupVm>),
    /// The add-in asks to connect: the code it shows.
    Pairing(Box<FusionPairingVm>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct FusionSetupVm {
    /// "OpenSpindle Add-In": installed in Fusion's add-ins folder, or Install (Update).
    pub add_in: InstallRowVm,
    /// "Autodesk Fusion is not connected", and how to connect: once the add-in was installed,
    /// restarting Fusion first.
    pub empty: EmptyVm,
    /// "Cannot listen for Autodesk Fusion connections…".
    pub error: Option<AlertVm>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FusionPairingVm {
    /// "Connection Code".
    pub label: &'static str,
    /// "Enter the six-digit code shown in Autodesk Fusion."
    pub hint: &'static str,
    /// The request's own: a new one starts with an empty code.
    pub request_id: String,
    /// Whether the code can be typed: not while it is checked or the request dismissed.
    pub code: Availability,
    /// Why pairing failed, or that the request ended.
    pub error: Option<String>,
    pub cancel: ActionVm,
    /// "Connect", pending while the code is checked: the code typed, once it has every digit.
    pub connect: SubmitVm<FusionPair>,
}

impl FusionPairingVm {
    /// How many digits the code has.
    pub const CODE_LENGTH: usize = 6;
}

/// Connect: pairs with the request by the code typed.
#[derive(Clone, Debug, PartialEq)]
pub struct FusionPair {
    pub(crate) request_id: String,
}

impl Submit for FusionPair {
    /// The code as typed.
    type Input = str;

    fn refusal(&self, code: &str) -> Option<String> {
        (code.chars().count() != FusionPairingVm::CODE_LENGTH)
            .then(|| "Enter the six-digit code shown in Autodesk Fusion.".to_owned())
    }

    fn command(&self, code: &str) -> Option<Command> {
        Some(Command::Import(ImportCmd::FusionPair {
            request_id: self.request_id.clone(),
            code: code.to_owned(),
        }))
    }
}
