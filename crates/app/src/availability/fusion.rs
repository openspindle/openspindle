//! Autodesk Fusion: its dialog while it is not connected, pairing with the code the add-in shows,
//! and its designs listed and sent, and sent setups updated, while it is connected and not busy
//! with another request.

use openspindle_ports::Availability;
use openspindle_ports::FusionReason;

use crate::command::ImportCmd;
use crate::state::{AppState, Work};

pub(crate) const CONNECT_FIRST: FusionReason = FusionReason::ConnectFirst;
const BUSY: FusionReason = FusionReason::Busy;

/// Whether a pairing code can be sent now: not while one is checked or the request dismissed.
pub fn pairing(state: &AppState) -> Availability {
    match (state.work.get(&Work::FusionPair), state.fusion.cancelling) {
        (Some(underway), _) => Availability::pending(underway.doing.clone()),
        (None, true) => Availability::pending(FusionReason::Cancelling),
        (None, false) => Availability::allowed(),
    }
}

/// The Fusion commands' rules; None for the commands of other features.
pub(crate) fn command(state: &AppState, cmd: &ImportCmd) -> Option<Availability> {
    let fusion = &state.fusion;
    let available = match cmd {
        ImportCmd::FusionPair { request_id, code } => pair(state, request_id, code),
        ImportCmd::FusionDismissPairing => match fusion.cancelling {
            true => Availability::pending(FusionReason::Cancelling),
            false => Availability::allowed(),
        },
        ImportCmd::FusionRefresh => connected_idle(state),
        ImportCmd::FusionDisconnect => idle(state),
        ImportCmd::FusionImportDocument(_) | ImportCmd::FusionUpdate { .. } => connected_idle(state),
        _ => return None,
    };
    Some(available)
}

/// The Autodesk Fusion dialog, which connects: while the add-in is not connected, or asks to
/// connect again.
pub(crate) fn open_dialog(state: &AppState) -> Availability {
    let fusion = &state.fusion;
    match fusion.status.connected && fusion.status.request.is_none() {
        true => Availability::unavailable(FusionReason::Connected),
        false => Availability::allowed(),
    }
}

/// Pairing with the request showing, with a code of six digits.
fn pair(state: &AppState, request_id: &str, code: &str) -> Availability {
    let pairing = pairing(state);
    if !pairing.allowed {
        return pairing;
    }
    let showing = state.fusion.status.request.as_ref().map(|request| request.request_id.as_str());
    if showing != Some(request_id) {
        return Availability::unavailable(FusionReason::CodeExpired);
    }
    match code.len() == 6 && code.bytes().all(|b| b.is_ascii_digit()) {
        true => Availability::allowed(),
        false => Availability::unavailable(FusionReason::EnterCode),
    }
}

/// Connected, then `idle`.
fn connected_idle(state: &AppState) -> Availability {
    match state.fusion.status.connected {
        true => idle(state),
        false => Availability::unavailable(CONNECT_FIRST),
    }
}

/// Not while the add-in answers another request.
fn idle(state: &AppState) -> Availability {
    match busy(state) {
        true => Availability::unavailable(BUSY),
        false => Availability::allowed(),
    }
}

/// Whether the add-in answers a request now: it takes one at a time.
pub(crate) fn busy(state: &AppState) -> bool {
    state.fusion.cancelling || state.work.first(&[Work::FusionSendDocument, Work::FusionPair]).is_some()
}
