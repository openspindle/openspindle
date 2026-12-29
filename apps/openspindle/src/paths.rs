//! Where the app keeps its data and its log.

use std::env;
use std::path::{Path, PathBuf};

/// The environment variable that overrides the data folder, for runs with a profile of their own.
const USER_DATA_ENV: &str = "OPENSPINDLE_USER_DATA";

/// Where the data folder came from, for the log.
#[derive(Debug, Clone, Copy)]
pub enum Origin {
    Argument,
    Environment,
    Default,
}

impl Origin {
    pub fn label(self) -> &'static str {
        match self {
            Self::Argument => "--user-data",
            Self::Environment => USER_DATA_ENV,
            Self::Default => "default",
        }
    }
}

/// The data folder: `--user-data`, else OPENSPINDLE_USER_DATA, else OpenSpindle in the system's
/// configuration folder (the folder earlier releases used, so a release reads what they
/// stored). Development runs keep theirs apart in OpenSpindle-egui-dev, as the other shells' dev
/// runs do, since they may run at the same time.
pub fn user_data(argument: Option<PathBuf>) -> Result<(PathBuf, Origin), String> {
    if let Some(folder) = argument {
        return Ok((folder, Origin::Argument));
    }
    if let Some(folder) = env::var_os(USER_DATA_ENV).filter(|folder| !folder.is_empty()) {
        return Ok((PathBuf::from(folder), Origin::Environment));
    }
    let name = if cfg!(debug_assertions) { "OpenSpindle-egui-dev" } else { "OpenSpindle" };
    Ok((config_dir()?.join(name), Origin::Default))
}

/// Where the log goes: ~/Library/Logs/OpenSpindle for an installed app on a Mac, as earlier
/// releases', and the data folder's logs in development, with a data folder of one's own,
/// and elsewhere.
pub fn logs(user_data: &Path, origin: Origin) -> PathBuf {
    if cfg!(target_os = "macos")
        && !cfg!(debug_assertions)
        && matches!(origin, Origin::Default)
        && let Some(home) = home_dir()
    {
        return home.join("Library/Logs/OpenSpindle");
    }
    user_data.join("logs")
}

fn home_dir() -> Option<PathBuf> {
    variable(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
}

fn variable(name: &str) -> Option<PathBuf> {
    env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from)
}

/// The system's folder for application data: Application Support on a Mac, %APPDATA% on
/// Windows and $XDG_CONFIG_HOME (or ~/.config) elsewhere.
fn config_dir() -> Result<PathBuf, String> {
    if cfg!(target_os = "macos") {
        return variable("HOME")
            .map(|home| home.join("Library/Application Support"))
            .ok_or_else(|| "HOME is not set".into());
    }
    if cfg!(windows) {
        return variable("APPDATA").ok_or_else(|| "APPDATA is not set".into());
    }
    variable("XDG_CONFIG_HOME")
        .or_else(|| variable("HOME").map(|home| home.join(".config")))
        .ok_or_else(|| "neither XDG_CONFIG_HOME nor HOME is set".into())
}

/// The environment variable that points the app at another assets folder.
const ASSETS_ENV: &str = "OPENSPINDLE_ASSETS";

/// The bundled assets (models, tool libraries, images): OPENSPINDLE_ASSETS, else an installed
/// app's (Resources/assets in a macOS bundle, or assets beside the executable), else the
/// repository's, for development runs.
pub fn assets() -> Result<PathBuf, String> {
    if let Some(folder) = variable(ASSETS_ENV) {
        if folder.is_dir() {
            return Ok(folder);
        }
        return Err(format!("{ASSETS_ENV} names {}, which is not a folder", folder.display()));
    }
    let mut tried = Vec::new();
    if let Some(dir) = env::current_exe().ok().and_then(|exe| exe.parent().map(Path::to_path_buf)) {
        tried.push(dir.join("../Resources/assets"));
        tried.push(dir.join("assets"));
    }
    tried.push(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets"));
    if let Some(folder) = tried.iter().find(|folder| folder.is_dir()) {
        return Ok(folder.canonicalize().unwrap_or_else(|_| folder.clone()));
    }
    let tried: Vec<String> = tried.iter().map(|folder| folder.display().to_string()).collect();
    Err(format!("none of {} is a folder", tried.join(", ")))
}

/// The Autodesk Fusion add-in that comes with the app (its OpenSpindleBridge folder): an
/// installed app's (Resources/fusion360 in a macOS bundle, or fusion360 beside the executable),
/// else the repository's, for development runs; None when there is none.
pub fn fusion_add_in() -> Option<PathBuf> {
    let name = openspindle_adapters::host::fusion_add_in::ADD_IN;
    let mut tried = Vec::new();
    if let Some(dir) = env::current_exe().ok().and_then(|exe| exe.parent().map(Path::to_path_buf)) {
        tried.push(dir.join("../Resources/fusion360").join(name));
        tried.push(dir.join("fusion360").join(name));
    }
    tried.push(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../integrations/fusion360").join(name));
    let folder = tried.into_iter().find(|folder| folder.is_dir())?;
    Some(folder.canonicalize().unwrap_or(folder))
}
