//! The sidebar device card's view model.

use super::ActionVm;
use crate::ImageVm;

/// The device card atop the sidebar: the connected machine's picture (its
/// machine definition's), its name, else the placeholder "Select Device", its address beneath. Clicking opens the
/// Connect dialog.
#[derive(Clone, Debug, PartialEq)]
pub struct DeviceCardVm {
    /// The connected machine's name; None shows the placeholder, muted.
    pub name: Option<String>,
    pub placeholder: &'static str,
    pub description: Option<String>,
    /// The machine definition's product picture; None draws the Cpu icon in its place.
    pub picture: Option<ImageVm>,
    pub action: ActionVm,
}
