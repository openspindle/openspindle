//! What the window takes without a control of its own: its keyboard shortcuts and files dropped
//! on it.

use std::path::PathBuf;

use openspindle_app::{Command, ImportCmd, Shortcut};

use super::EmptyVm;

/// A keyboard shortcut of the catalog (`ShellVm::shortcuts`): the keys, what they emit, and
/// whether they emit it now.
#[derive(Clone, Debug, PartialEq)]
pub struct ShortcutVm {
    pub shortcut: Shortcut,
    pub command: Command,
    /// It works while a text field has the keyboard (Stop's only).
    pub while_typing: bool,
    /// Its menu item or tab is enabled (or it has none); a disabled one is taken but emits
    /// nothing.
    pub enabled: bool,
}

/// What files dragged over the window are told.
#[derive(Clone, Debug, PartialEq)]
pub struct DropVm {
    /// "Drop NC files or a project", over the extensions taken: ".nc · .cnc · … · .stpnc · .step".
    pub empty: EmptyVm,
}

impl DropVm {
    /// What dropping `paths` emits: a project opens, NC programs are imported.
    pub fn command(&self, paths: Vec<PathBuf>) -> Command {
        Command::Import(ImportCmd::Drop(paths))
    }
}
