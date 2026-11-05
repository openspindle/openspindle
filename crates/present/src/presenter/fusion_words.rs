//! Why Autodesk Fusion, its pairing or what it sends refuse a request now, or how a send ended, as views say it.

use openspindle_ports::FusionReason;

/// A fusion reason as a sentence.
pub(crate) fn fusion_text(reason: &FusionReason) -> String {
    match reason {
        FusionReason::SentWhileDisconnected => {
            "Autodesk Fusion sent a setup. Connect Autodesk Fusion to take it: in Fusion, click \
             OpenSpindle › Connect to OpenSpindle."
                .to_owned()
        }
        FusionReason::ConnectFirst => {
            "Connect Autodesk Fusion first: in Fusion, click OpenSpindle › Connect to OpenSpindle.".to_owned()
        }
        FusionReason::Busy => "Autodesk Fusion is busy.".to_owned(),
        FusionReason::Cancelling => "Cancelling…".to_owned(),
        FusionReason::CodeExpired => {
            "This request has expired or ended. Click Connect to OpenSpindle in Fusion for a new code."
                .to_owned()
        }
        FusionReason::EnterCode => "Enter the six-digit code shown in Autodesk Fusion.".to_owned(),
        FusionReason::Connected => "Autodesk Fusion is connected.".to_owned(),
        FusionReason::NotFromFusion => "This operation did not come from Autodesk Fusion.".to_owned(),
        FusionReason::SendExpired => "The send from Fusion expired.".to_owned(),
        FusionReason::SetupNotWaiting => {
            "This setup sent from Autodesk Fusion is no longer waiting.".to_owned()
        }
        FusionReason::FixtureNotWaiting => {
            "This fixture sent from Autodesk Fusion is no longer waiting.".to_owned()
        }
        FusionReason::SetupBeingImported => {
            "A setup sent from Autodesk Fusion is being imported. Send this one again once it is in."
                .to_owned()
        }
        FusionReason::FixtureBeingAdded => {
            "A fixture sent from Autodesk Fusion is being added. Send this one again once it is in."
                .to_owned()
        }
        FusionReason::LibraryLoading => "The Models library is still loading.".to_owned(),
        FusionReason::DocumentNotSent { name, error } => {
            format!("Autodesk Fusion did not send {name}: {error}")
        }
        FusionReason::SaveDesignOnce { name } => {
            format!("Save the Fusion design of {name} once, then send it again.")
        }
        FusionReason::SetupNotTaken { error } => {
            format!("The setup sent from Autodesk Fusion could not be taken: {error}")
        }
        FusionReason::FixtureNotAdded { error } => {
            format!("The fixture sent from Autodesk Fusion could not be added: {error}")
        }
        FusionReason::LinkNotStored { error } => {
            format!("Saved, but Fusion could not store the link: {error}")
        }
    }
}
