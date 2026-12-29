//! The Device page's header view model.

use super::{ActionVm, AlertVm};

/// The device page's header: the device, its buttons and the alerts under
/// them, in order.
#[derive(Clone, Debug, PartialEq)]
pub struct DeviceHeaderVm {
    /// The connected machine's picture, before its name, as its machine definition pictures it;
    /// None without a connected machine or a picture.
    pub picture: Option<crate::vm::MediaVm>,
    /// The device's name, else "Machine".
    pub name: String,
    pub host: Option<String>,
    /// "Connect…": opens the Connect dialog.
    pub connection: ActionVm,
    /// "Unlock", while the machine is in alarm.
    pub unlock: Option<ActionVm>,
    /// "Reset": restarts the machine's controller, asking first.
    pub reset: ActionVm,
    /// Always shown; enabled as the snapshot allows it.
    pub stop: ActionVm,
    /// Under them, in order: "Saved settings take effect after a restart." with its "Reset"; "The
    /// machine is restarting." and the operation in progress ("Homing…"), pending; the last
    /// command's error with its dismiss, or the connection's error while no command error
    /// shows.
    pub alerts: Vec<AlertVm>,
}
