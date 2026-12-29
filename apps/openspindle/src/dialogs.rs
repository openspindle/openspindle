//! The native file dialogs (rfd) behind the `FileDialogs` port. A dialog is asked for from any
//! thread, and built on the UI thread when the next frame starts (`DialogHost::show_asked`), as
//! macOS builds its panels there. The dialog runs asynchronously: the window keeps painting
//! while it is open, and nothing waits on the UI thread.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;

use openspindle_ports::host::{FileFilter, HostError};
use openspindle_ports::{BoxFuture, FileDialogs, FileKind};
use tokio::sync::{mpsc, oneshot};

/// Dialogs asked for and not yet shown; more wait for room.
const WAITING: usize = 4;

/// A dialog that is open, answering with the files the user chose (none when cancelled).
type Shown = Pin<Box<dyn Future<Output = Vec<PathBuf>> + Send>>;

enum Ask {
    Open,
    Save {
        suggested_name: String,
    },
    /// Files of any kind `filter` names.
    OpenFiles {
        title: String,
        filter: FileFilter,
    },
    SaveFile {
        title: String,
        suggested_name: String,
        filter: FileFilter,
    },
}

struct Request {
    ask: Ask,
    reply: oneshot::Sender<Shown>,
}

/// The port: asks the UI thread for a dialog and waits for the user's answer.
pub struct RfdDialogs {
    requests: mpsc::Sender<Request>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

/// The UI thread's end: shows the dialogs asked for.
pub struct DialogHost {
    requests: mpsc::Receiver<Request>,
    kind: FileKind,
}

/// The dialogs for the repository's project files, and the host that shows them. `wake` starts
/// a frame, so the host sees a request promptly.
pub fn rfd_dialogs(kind: FileKind, wake: Arc<dyn Fn() + Send + Sync>) -> (RfdDialogs, DialogHost) {
    let (requests, waiting) = mpsc::channel(WAITING);
    (RfdDialogs { requests, wake }, DialogHost { requests: waiting, kind })
}

impl RfdDialogs {
    async fn ask(&self, ask: Ask) -> Vec<PathBuf> {
        let (reply, shown) = oneshot::channel();
        if self.requests.send(Request { ask, reply }).await.is_err() {
            log::warn!("A file dialog was asked for after the window closed");
            return Vec::new();
        }
        (self.wake)();
        match shown.await {
            Ok(shown) => shown.await,
            Err(_) => Vec::new(),
        }
    }

    async fn ask_one(&self, ask: Ask) -> Option<PathBuf> {
        self.ask(ask).await.into_iter().next()
    }
}

fn one(handle: Option<rfd::FileHandle>) -> Vec<PathBuf> {
    handle.map(PathBuf::from).into_iter().collect()
}

fn filtered(dialog: rfd::AsyncFileDialog, filter: &FileFilter) -> rfd::AsyncFileDialog {
    if filter.extensions.is_empty() {
        return dialog;
    }
    dialog.add_filter(&filter.name, &filter.extensions)
}

impl FileDialogs for RfdDialogs {
    fn open_project(&self) -> BoxFuture<'_, Option<PathBuf>> {
        Box::pin(self.ask_one(Ask::Open))
    }

    fn save_project(&self, suggested_name: String) -> BoxFuture<'_, Option<PathBuf>> {
        Box::pin(self.ask_one(Ask::Save { suggested_name }))
    }

    fn open_files(&self, title: String, filter: FileFilter) -> BoxFuture<'_, Vec<PathBuf>> {
        Box::pin(self.ask(Ask::OpenFiles { title, filter }))
    }

    fn save_file(
        &self,
        title: String,
        suggested_name: String,
        filter: FileFilter,
    ) -> BoxFuture<'_, Option<PathBuf>> {
        Box::pin(self.ask_one(Ask::SaveFile { title, suggested_name, filter }))
    }

    fn open_url(&self, url: String) -> BoxFuture<'_, Result<(), HostError>> {
        Box::pin(async move {
            match tokio::task::spawn_blocking(move || open_in_browser(&url)).await {
                Ok(result) => result,
                Err(error) => Err(HostError::NotAvailable(format!("The browser did not open: {error}"))),
            }
        })
    }
}

/// Opens an `https://` URL or the app's exact macOS notification settings URL, as one argument
/// and never through a shell. Blocks until the opener has handed it on.
fn open_in_browser(url: &str) -> Result<(), HostError> {
    let notification_settings =
        cfg!(target_os = "macos") && url == openspindle_app::NOTIFICATION_SETTINGS_URL;
    if !url.starts_with("https://") && !notification_settings {
        return Err(HostError::Refused("Only https:// links and notification settings are opened.".into()));
    }
    let mut command = if cfg!(target_os = "macos") {
        std::process::Command::new("open")
    } else if cfg!(target_os = "windows") {
        let mut command = std::process::Command::new("rundll32");
        command.arg("url.dll,FileProtocolHandler");
        command
    } else {
        std::process::Command::new("xdg-open")
    };
    match command.arg(url).status() {
        Ok(status) if status.success() => Ok(()),
        Ok(status) => Err(HostError::NotAvailable(format!("The browser did not open ({status})."))),
        Err(error) => Err(HostError::NotAvailable(format!("The browser did not open: {error}"))),
    }
}

impl DialogHost {
    /// Opens the dialogs asked for since the last frame. Call on the UI thread. The dialogs get
    /// no parent, so on Windows and Linux the window stays usable while one is open. On macOS
    /// rfd opens them as a sheet on the window, which takes its input until it closes; Stop is
    /// then in the menu bar (Machine › Stop, ⌘.), which the sheet does not hold. Without the
    /// native menus the app refuses to open one while a job runs (`Core::set_dialogs_hide_stop`).
    pub fn show_asked(&mut self) {
        while let Ok(Request { ask, reply }) = self.requests.try_recv() {
            let project = || rfd::AsyncFileDialog::new().add_filter(self.kind.name, self.kind.extensions);
            let shown: Shown = match ask {
                Ask::Open => {
                    let open = project().set_title("Open project").pick_file();
                    Box::pin(async move { one(open.await) })
                }
                Ask::Save { suggested_name } => {
                    let save = project()
                        .set_title("Save project")
                        .set_file_name(self.with_extension(suggested_name))
                        .save_file();
                    Box::pin(async move { one(save.await) })
                }
                Ask::OpenFiles { title, filter } => {
                    let open = filtered(rfd::AsyncFileDialog::new(), &filter).set_title(title).pick_files();
                    Box::pin(async move {
                        open.await.unwrap_or_default().into_iter().map(PathBuf::from).collect()
                    })
                }
                Ask::SaveFile { title, suggested_name, filter } => {
                    let save = filtered(rfd::AsyncFileDialog::new(), &filter)
                        .set_title(title)
                        .set_file_name(suggested_name)
                        .save_file();
                    Box::pin(async move { one(save.await) })
                }
            };
            // The asker may have given up; its dialog closes with it.
            let _ = reply.send(shown);
        }
    }

    /// The suggested name, with the kind's first extension when it has none.
    fn with_extension(&self, name: String) -> String {
        match self.kind.extensions.first() {
            Some(extension) if Path::new(&name).extension().is_none() => format!("{name}.{extension}"),
            _ => name,
        }
    }
}
