//! Reading and writing the files the user chose (imports, dropped files, exports), off the UI
//! thread. A write replaces the file as a whole (`host::fs::write_atomic`). Linked PCB files
//! (`host::files`) are only read.

use std::path::PathBuf;
use std::sync::Arc;

use openspindle_host::files::{
    FileKind, LinkedFileStatus, ReadError, linked_path_error, linked_status, read_linked,
};
use openspindle_ports::host::{LinkedRead, LinkedStatus};
use openspindle_ports::{BoxFuture, FilesPort, HostError};

#[derive(Clone, Copy, Debug, Default)]
pub struct HostFiles;

fn io_error(path: PathBuf, error: &std::io::Error) -> HostError {
    HostError::Io { path, message: error.to_string() }
}

impl FilesPort for HostFiles {
    fn read(&self, path: PathBuf) -> BoxFuture<'_, Result<Arc<[u8]>, HostError>> {
        Box::pin(async move {
            match tokio::fs::read(&path).await {
                Ok(bytes) => Ok(Arc::from(bytes)),
                Err(error) => Err(io_error(path, &error)),
            }
        })
    }

    fn write(&self, path: PathBuf, bytes: Arc<[u8]>) -> BoxFuture<'_, Result<(), HostError>> {
        Box::pin(async move {
            let written = tokio::task::spawn_blocking({
                let path = path.clone();
                move || openspindle_host::fs::write_atomic(&path, &bytes)
            })
            .await;
            match written {
                Ok(Ok(())) => Ok(()),
                Ok(Err(error)) => Err(io_error(path, &error)),
                Err(error) => Err(HostError::Io { path, message: error.to_string() }),
            }
        })
    }

    fn linked_status(&self, path: PathBuf) -> BoxFuture<'_, LinkedStatus> {
        Box::pin(async move {
            if let Some(reason) = linked_path_error(FileKind::Pcb, &path.to_string_lossy()) {
                return LinkedStatus::Unreadable { reason };
            }
            let status = tokio::task::spawn_blocking(move || linked_status(FileKind::Pcb, &path)).await;
            match status {
                Ok(LinkedFileStatus::Found { sha256, modified_at }) => {
                    LinkedStatus::Found { sha256, modified_at }
                }
                Ok(LinkedFileStatus::Missing) => LinkedStatus::Missing,
                Ok(LinkedFileStatus::Unreadable { reason }) => LinkedStatus::Unreadable { reason },
                Err(error) => LinkedStatus::Unreadable { reason: error.to_string() },
            }
        })
    }

    fn read_linked(&self, path: PathBuf) -> BoxFuture<'_, Result<LinkedRead, HostError>> {
        Box::pin(async move {
            if let Some(reason) = linked_path_error(FileKind::Pcb, &path.to_string_lossy()) {
                return Err(HostError::Refused(reason));
            }
            let at = path.clone();
            let read = tokio::task::spawn_blocking(move || read_linked(FileKind::Pcb, &at))
                .await
                .map_err(|error| HostError::Refused(error.to_string()))?;
            match read {
                Ok(read) => Ok(LinkedRead {
                    name: read.file_name,
                    bytes: Arc::from(read.contents.into_bytes()),
                    modified_at: read.modified_at,
                }),
                Err(ReadError::Io(error)) => Err(HostError::Io { path, message: error.to_string() }),
                Err(ReadError::Refused(reason)) => Err(HostError::Refused(reason)),
            }
        })
    }
}
