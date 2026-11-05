//! Whether something of OpenSpindle's is installed in another app: OpenSpindle in an AI app
//! (`AgentInstall`), or its add-in in Autodesk Fusion (`FusionAddIn`).

use serde::{Deserialize, Serialize};

/// Whether something of OpenSpindle's is installed in another app.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum InstallState {
    /// It cannot be installed: the app, or what Install puts in it, is not found.
    NotFound,
    /// It can be installed.
    Available,
    /// It is installed as Install would install it.
    Installed,
    /// It is installed, differently: Install updates it.
    Outdated,
}
