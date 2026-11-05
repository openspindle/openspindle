//! PCB conversion with pcb2gcode (`host::pcb` and `host::pcb_convert`): the program the
//! settings choose or the one found where Homebrew installs it, its status, and converting the
//! operation's file with it on the app's runtime, cancelled when the port's future is dropped.

use std::path::Path;
use std::sync::Arc;

use openspindle_domain::pcb::generation::{WarningContext, operation_warnings};
use openspindle_host::pcb::{PcbService, PcbStatus as HostStatus};
use openspindle_host::pcb_convert::{ConvertResult, PcbError};
use openspindle_ports::host::{PcbFailure, PcbProgram, PcbRequest, PcbResult, PcbState, PcbStatus};
use openspindle_ports::{BoxFuture, HostError, PcbPort};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

/// pcb2gcode's settings, kept in the data folder's pcb.json.
#[derive(Clone)]
pub struct HostPcb {
    service: Arc<PcbService>,
}

impl HostPcb {
    pub fn new(user_data: &Path) -> Self {
        let service = PcbService::new(user_data);
        for problem in &service.load_problems {
            log::warn!("{problem}");
        }
        Self { service: Arc::new(service) }
    }
}

impl std::fmt::Debug for HostPcb {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HostPcb").field("executable", &self.service.executable()).finish()
    }
}

/// The host's status as the port's: "degraded" (it ran but failed) needs setup too.
fn status(status: HostStatus) -> PcbStatus {
    let state = match status.status {
        "ready" => PcbState::Ready,
        _ => PcbState::SetupNeeded,
    };
    PcbStatus { executable: status.executable, state, message: status.message }
}

impl PcbPort for HostPcb {
    fn convert(&self, request: PcbRequest) -> BoxFuture<'_, Result<PcbResult, PcbFailure>> {
        Box::pin(async move {
            let body = request_json(&request)?;
            let cancel = CancellationToken::new();
            // Dropping this call's future (the conversion's task aborted) stops pcb2gcode.
            let _guard = cancel.clone().drop_guard();
            let converted = self.service.convert(&body, &cancel).await.map_err(failure)?;
            Ok(result(&request, converted))
        })
    }

    fn executable(&self) -> Option<String> {
        self.service.executable()
    }

    fn set_executable(&self, executable: Option<String>) -> BoxFuture<'_, Result<PcbStatus, HostError>> {
        Box::pin(async move {
            self.service.set_executable(executable).await.map(status).map_err(HostError::Refused)
        })
    }

    fn status(&self) -> BoxFuture<'_, PcbStatus> {
        Box::pin(async move { status(self.service.status().await) })
    }
}

/// The converter's version 1 request (`PcbGenerationRequestSchema`): each file's text by its
/// role, and the parameters. A file that is not UTF-8 text is refused as the converter refuses
/// one.
pub fn request_json(request: &PcbRequest) -> Result<Value, PcbFailure> {
    let mut files = Vec::with_capacity(request.files.len());
    for file in &request.files {
        let Ok(content) = std::str::from_utf8(&file.bytes) else {
            return Err(PcbFailure::Input {
                message: format!("{} must contain valid UTF-8 text.", file.name),
                slots: Vec::new(),
            });
        };
        files.push(json!({ "role": file.role, "name": file.name, "content": content }));
    }
    Ok(json!({ "schemaVersion": 1, "files": files, "parameters": request.parameters }))
}

/// Why the converter made nothing, in the port's words.
pub fn failure(error: PcbError) -> PcbFailure {
    match error {
        PcbError::Cancelled => PcbFailure::Cancelled,
        PcbError::Input { message, slots } => PcbFailure::Input { message, slots: slots.unwrap_or_default() },
        PcbError::Parameter(issue) => PcbFailure::Parameter(issue),
        PcbError::Unavailable(message) => PcbFailure::Unavailable(message),
        PcbError::Failed(message) => PcbFailure::Failed(message),
    }
}

/// The programs it made, and the warnings worth showing for the operation it was asked for.
pub fn result(request: &PcbRequest, converted: ConvertResult) -> PcbResult {
    let role = request.files.first().map_or("", |file| file.role.as_str());
    let warnings = operation_warnings(
        &converted.warnings,
        WarningContext {
            role,
            drill_side: request.parameters.get("drillSide").and_then(Value::as_str),
            zero_start: request.parameters.get("zeroStart").and_then(Value::as_bool),
        },
    );
    PcbResult {
        programs: converted
            .programs
            .into_iter()
            .map(|program| PcbProgram { name: program.name, nc: program.source.into() })
            .collect(),
        log: String::new(),
        warnings,
    }
}
