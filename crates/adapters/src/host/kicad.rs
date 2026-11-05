//! KiCad (`host::kicad`): a board plotted by the kicad-cli of the KiCad the user installed, on
//! the app's runtime, stopped when the port's future is dropped.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use openspindle_host::kicad::{KicadError, KicadService};
use openspindle_ports::host::KicadPlot;
use openspindle_ports::{BoxFuture, HostError, KicadPort, PcbSource};
use tokio_util::sync::CancellationToken;

#[derive(Clone)]
pub struct HostKicad {
    service: Arc<KicadService>,
}

impl HostKicad {
    pub fn new(user_data: &Path) -> Self {
        Self { service: Arc::new(KicadService::new(user_data)) }
    }
}

impl std::fmt::Debug for HostKicad {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HostKicad").finish_non_exhaustive()
    }
}

impl KicadPort for HostKicad {
    fn plot(&self, board: PathBuf) -> BoxFuture<'_, Result<KicadPlot, HostError>> {
        Box::pin(async move {
            let cancel = CancellationToken::new();
            // Dropping this call's future stops kicad-cli.
            let _guard = cancel.clone().drop_guard();
            let plot = self.service.plot(&board, &cancel).await.map_err(|error| match error {
                KicadError::Unavailable(message) => HostError::NotAvailable(message),
                KicadError::Refused(message) => HostError::Refused(message),
                KicadError::Failed(message) => HostError::Format(message),
                KicadError::Cancelled => HostError::Cancelled,
            })?;
            let files = plot
                .files
                .into_iter()
                .map(|file| PcbSource { name: file.name, bytes: file.bytes.into(), link: None })
                .collect();
            Ok(KicadPlot { files, notes: plot.notes })
        })
    }
}
