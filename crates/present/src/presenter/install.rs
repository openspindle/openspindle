//! A row installing something of OpenSpindle's in another app (`InstallRowVm`): the AI Agents
//! dialog's apps and the Fusion dialog's add-in.

use openspindle_app::{AppState, Command};
use openspindle_ports::host::InstallState;

use super::action;
use crate::Availability;
use crate::vm::{ActionVm, InstallRowVm};

const COPY_LABEL: &str = "Copy Command";

/// `name`'s row, as the host last found it (`found`: its state, and why it is NotFound), Install
/// (Update, Reinstall) sending `command`; "Looking…" until the host has looked. `copy` is what Copy gives,
/// where it can be set up only by hand.
pub(super) fn install_row(
    state: &AppState,
    name: &'static str,
    found: Option<(InstallState, Option<&str>)>,
    command: Command,
    copy: Option<String>,
) -> InstallRowVm {
    let row = |state_label, install| InstallRowVm {
        name,
        state: state_label,
        install,
        copy: copy.clone(),
        copy_label: COPY_LABEL,
    };
    let Some((found, reason)) = found else {
        return row(Some("Looking…"), None);
    };
    match found {
        InstallState::Installed => row(Some("Installed"), Some(action(state, "Reinstall", command))),
        InstallState::Available => row(None, Some(action(state, "Install", command))),
        InstallState::Outdated => row(None, Some(action(state, "Update", command))),
        InstallState::NotFound => {
            let unavailable = Availability::unavailable(reason.unwrap_or_default().to_owned());
            row(None, Some(ActionVm::new("Install", command, unavailable)))
        }
    }
}
