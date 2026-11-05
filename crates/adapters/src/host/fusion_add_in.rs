//! OpenSpindle's add-in in Autodesk Fusion's add-ins folder (`host::fusion_add_in`) as the
//! `FusionAddInPort`: NotFound without Fusion's API folder or without the app's add-in,
//! Available without the add-in there, Installed when its files are the app's, Outdated when
//! they differ.

use std::path::PathBuf;

use openspindle_host::fusion_add_in::{self, installed_path, same_files};
use openspindle_ports::host::{FusionAddIn, InstallState};
use openspindle_ports::{BoxFuture, FusionAddInPort, HostError};

/// The add-in's folder name, as the app carries it and Fusion's add-ins folder has it.
pub use openspindle_host::fusion_add_in::ADD_IN;

const NO_FUSION: &str = "Autodesk Fusion is not installed.";
const NO_ADD_IN: &str = "The add-in does not come with this build of OpenSpindle.";

pub struct HostFusionAddIn {
    /// The add-in that comes with the app; None where this build has none.
    bundled: Option<PathBuf>,
    /// Fusion's API folder, which its add-ins folder is in; None where this system has none.
    api: Option<PathBuf>,
}

impl HostFusionAddIn {
    /// The add-in `bundled`, installed in Fusion's API folder `api`: the system's Fusion
    /// (`fusion_add_in::fusion_api_dir`) for the app, a scratch folder for a run kept apart.
    pub fn new(bundled: Option<PathBuf>, api: Option<PathBuf>) -> Self {
        Self { bundled, api }
    }

    /// The add-in `bundled`, installed where this system's Fusion loads add-ins from.
    pub fn for_system(bundled: Option<PathBuf>) -> Self {
        Self::new(bundled, fusion_add_in::fusion_api_dir())
    }
}

/// The add-in in `api` compared with `bundled`.
fn look(bundled: Option<&PathBuf>, api: Option<&PathBuf>) -> FusionAddIn {
    let target = api.map(|api| installed_path(api));
    let found = |state, reason: Option<String>| FusionAddIn { state, target: target.clone(), reason };
    let Some(api) = api.filter(|api| api.is_dir()) else {
        return found(InstallState::NotFound, Some(NO_FUSION.to_owned()));
    };
    let Some(bundled) = bundled.filter(|bundled| bundled.is_dir()) else {
        return found(InstallState::NotFound, Some(NO_ADD_IN.to_owned()));
    };
    let installed = installed_path(api);
    if !installed.exists() {
        return found(InstallState::Available, None);
    }
    match same_files(bundled, &installed) {
        Ok(true) => found(InstallState::Installed, None),
        Ok(false) => found(InstallState::Outdated, None),
        Err(error) => found(
            InstallState::NotFound,
            Some(format!("{} could not be read: {error}.", installed.display())),
        ),
    }
}

impl FusionAddInPort for HostFusionAddIn {
    fn look(&self) -> BoxFuture<'_, FusionAddIn> {
        let (bundled, api) = (self.bundled.clone(), self.api.clone());
        Box::pin(async move {
            let target = api.as_ref().map(|api| installed_path(api));
            tokio::task::spawn_blocking(move || look(bundled.as_ref(), api.as_ref())).await.unwrap_or_else(
                |error| FusionAddIn {
                    state: InstallState::NotFound,
                    target,
                    reason: Some(format!("Looking for the add-in stopped: {error}.")),
                },
            )
        })
    }

    fn install(&self) -> BoxFuture<'_, Result<(), HostError>> {
        let (bundled, api) = (self.bundled.clone(), self.api.clone());
        Box::pin(async move {
            tokio::task::spawn_blocking(move || {
                let current = look(bundled.as_ref(), api.as_ref());
                let refused =
                    || HostError::Refused(current.reason.clone().unwrap_or_else(|| NO_FUSION.to_owned()));
                if current.state == InstallState::NotFound {
                    return Err(refused());
                }
                let (Some(bundled), Some(api)) = (bundled, api) else { return Err(refused()) };
                fusion_add_in::install(&bundled, &api)
                    .map_err(|error| HostError::Io { path: installed_path(&api), message: error.to_string() })
            })
            .await
            .map_err(|error| HostError::Format(format!("Installing stopped: {error}")))?
        })
    }
}
