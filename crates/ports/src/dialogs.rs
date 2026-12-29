//! File dialogs: where the user picks a project file to open or a place to save one.

use std::path::PathBuf;

use crate::BoxFuture;
use crate::host::{FileFilter, HostError};

/// Native file dialogs. Async: the window keeps painting (and Stop stays clickable) while one is
/// open. A cancelled dialog is `None`, not an error.
pub trait FileDialogs: Send + Sync {
    /// The project file to open; None when the user cancels.
    fn open_project(&self) -> BoxFuture<'_, Option<PathBuf>>;
    /// Where to save the project, suggesting `suggested_name`; None when the user cancels.
    fn save_project(&self, suggested_name: String) -> BoxFuture<'_, Option<PathBuf>>;
    /// Files to read (an import, Gerber files, a model); empty when the user cancels.
    fn open_files(&self, title: String, filter: FileFilter) -> BoxFuture<'_, Vec<PathBuf>>;
    /// Where to write a file (an export), suggesting `suggested_name`; None when the user
    /// cancels.
    fn save_file(
        &self,
        title: String,
        suggested_name: String,
        filter: FileFilter,
    ) -> BoxFuture<'_, Option<PathBuf>>;

    /// Opens `url` in the user's browser (Open GitHub issue, Check for Updates). Only the root's
    /// dialogs can: they take `https://` URLs only.
    fn open_url(&self, _url: String) -> BoxFuture<'_, Result<(), HostError>> {
        Box::pin(async { Err(HostError::NotAvailable("Opening links is not available here.".into())) })
    }
}
