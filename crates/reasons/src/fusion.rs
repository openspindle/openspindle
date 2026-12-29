//! Why Autodesk Fusion, its pairing or what it sends refuse a request now, or how a send ended.

use serde::{Deserialize, Serialize};

/// Why Autodesk Fusion, its pairing or what it sends refuse a request now, or how a send ended.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "fusion", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum FusionReason {
    /// "Autodesk Fusion sent a setup. Connect Autodesk Fusion to take it: …"
    SentWhileDisconnected,
    /// "Connect Autodesk Fusion first: in Fusion, click OpenSpindle › Connect to OpenSpindle."
    ConnectFirst,
    /// "Autodesk Fusion is busy."
    Busy,
    /// "Cancelling…"
    Cancelling,
    /// "This request has expired or ended. Click Connect to OpenSpindle in Fusion for a new code."
    CodeExpired,
    /// "Enter the six-digit code shown in Autodesk Fusion."
    EnterCode,
    /// "Autodesk Fusion is connected."
    Connected,
    /// "This operation did not come from Autodesk Fusion."
    NotFromFusion,
    /// "The send from Fusion expired."
    SendExpired,
    /// "This setup sent from Autodesk Fusion is no longer waiting."
    SetupNotWaiting,
    /// "This fixture sent from Autodesk Fusion is no longer waiting."
    FixtureNotWaiting,
    /// "A setup sent from Autodesk Fusion is being imported. Send this one again once it is in."
    SetupBeingImported,
    /// "A fixture sent from Autodesk Fusion is being added. Send this one again once it is in."
    FixtureBeingAdded,
    /// "The Models library is still loading."
    LibraryLoading,
    /// "Autodesk Fusion did not send Clamps v64: …"
    DocumentNotSent {
        name: String,
        error: String,
    },
    SaveDesignOnce {
        name: String,
    },
    SetupNotTaken {
        error: String,
    },
    FixtureNotAdded {
        error: String,
    },
    LinkNotStored {
        error: String,
    },
}
