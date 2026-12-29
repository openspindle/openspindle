//! Reading and saving the machine's configuration file, each
//! transfer verified through the firmware protocol.

use std::cell::RefCell;
use std::fmt::Write as _;
use std::rc::{Rc, Weak};
use std::sync::Arc;

use md5::{Digest, Md5};
use openspindle_machine_contract::command_rules::{AdmissionRequest, Operation};
use openspindle_machine_contract::configuration::{
    ConfigurationChange, FirmwareConfiguration, WriteConfigurationRequest, validate_configuration_content,
};

use crate::firmware::adapter::{
    ConfigurationProtocol, ConfigurationSetting, DownloadProtocol, InboundFrame, OutboundFrame,
    TransferError, TransferProtocol, excerpt,
};

use super::super::abort::AbortSignal;
use super::super::errors::{MachineError, MachineErrorCode, MachineResult, refused, rejected};
use super::super::session::{MachineSession, ReplyEvent, ReplyOptions, ReplyVerdict};
use super::context::{OperationContext, fresh_diagnostic_status, fresh_status, require_admission};

const TRANSFER_MS: f64 = 30_000.0;

/// Abandons the transfer in flight: the frames to send. The controller keeps it while a transfer
/// owns the link, so its Stop can cancel the transfer.
pub type TransferCancel = Rc<dyn Fn() -> Vec<OutboundFrame>>;

/// What the controller gives a configuration read or save.
pub struct ConfigurationHooks {
    /// The operation's own signal (the controller's Stop), apart from a caller's.
    pub operation_signal: AbortSignal,
    pub connection_id: String,
    /// Called with the transfer's cancel when it starts owning the link, and with None once it
    /// no longer does.
    pub transferring: Rc<dyn Fn(Option<TransferCancel>)>,
}

/// A configuration file's MD5, lowercase hex: its revision.
pub fn md5_hex(bytes: &[u8]) -> String {
    let mut hex = String::with_capacity(32);
    for byte in Md5::digest(bytes) {
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}

/// A download or an upload, as the link sees either.
trait FileTransfer {
    fn finished(&self) -> bool;
    fn start(&mut self) -> Vec<OutboundFrame>;
    fn receive(&mut self, frame: &InboundFrame) -> Result<Vec<OutboundFrame>, TransferError>;
    fn cancel(&mut self) -> Vec<OutboundFrame>;
}

impl FileTransfer for Box<dyn DownloadProtocol> {
    fn finished(&self) -> bool {
        DownloadProtocol::finished(self.as_ref())
    }

    fn start(&mut self) -> Vec<OutboundFrame> {
        DownloadProtocol::start(self.as_mut())
    }

    fn receive(&mut self, frame: &InboundFrame) -> Result<Vec<OutboundFrame>, TransferError> {
        DownloadProtocol::receive(self.as_mut(), frame)
    }

    fn cancel(&mut self) -> Vec<OutboundFrame> {
        DownloadProtocol::cancel(self.as_mut())
    }
}

impl FileTransfer for Box<dyn TransferProtocol> {
    fn finished(&self) -> bool {
        TransferProtocol::finished(self.as_ref())
    }

    fn start(&mut self) -> Vec<OutboundFrame> {
        TransferProtocol::start(self.as_mut())
    }

    fn receive(&mut self, frame: &InboundFrame) -> Result<Vec<OutboundFrame>, TransferError> {
        TransferProtocol::receive(self.as_mut(), frame)
    }

    fn cancel(&mut self) -> Vec<OutboundFrame> {
        TransferProtocol::cancel(self.as_mut())
    }
}

fn unverified(message: impl Into<String>) -> MachineError {
    MachineError::new(MachineErrorCode::Unverified, message)
}

/// What one transfer frame does: the frames it answers with are sent, and the transfer is done
/// once the device acknowledged closing the file.
fn advance<P: FileTransfer>(
    session: &Weak<MachineSession>,
    protocol: &RefCell<P>,
    frame: &InboundFrame,
) -> MachineResult<bool> {
    let frames = protocol
        .try_borrow_mut()
        .map_err(|_| unverified("Invalid configuration transfer response."))?
        .receive(frame)
        .map_err(|error| unverified(error.0))?;
    let Some(session) = session.upgrade() else { return Err(unverified("The machine is disconnected.")) };
    for frame in &frames {
        session.send(frame).map_err(|error| unverified(error.message))?;
    }
    Ok(protocol.try_borrow().is_ok_and(|protocol| protocol.finished()))
}

/// Owns the framed link until the device acknowledges closing the file.
async fn transfer_file<P: FileTransfer + 'static>(
    context: &OperationContext,
    protocol: &Rc<RefCell<P>>,
    hooks: &ConfigurationHooks,
) -> MachineResult<()> {
    let session = &context.session;
    let cancel: TransferCancel = {
        let protocol = protocol.clone();
        Rc::new(move || protocol.try_borrow_mut().map(|mut protocol| protocol.cancel()).unwrap_or_default())
    };
    (hooks.transferring)(Some(cancel));
    let suspension = session.suspend_polling();
    let start = protocol.borrow_mut().start();
    let handler = {
        let protocol = protocol.clone();
        let session = Rc::downgrade(session);
        move |event: &ReplyEvent| match event {
            ReplyEvent::ConfigError => {
                ReplyVerdict::Fail(rejected("The machine refused the configuration transfer."))
            }
            ReplyEvent::Line(line) if line.kind.is_failure() => ReplyVerdict::Fail(rejected(format!(
                "Configuration transfer failed: {}",
                excerpt(&line.text)
            ))),
            ReplyEvent::Transfer(frame) => match advance(&session, &protocol, frame) {
                Ok(true) => ReplyVerdict::Done(()),
                Ok(false) => ReplyVerdict::Consumed,
                Err(error) => ReplyVerdict::Fail(error),
            },
            ReplyEvent::Line(_) | ReplyEvent::ConfigLine(_) => ReplyVerdict::Ignored,
        }
    };
    let result = session
        .request(
            start,
            handler,
            ReplyOptions::new(TRANSFER_MS, "The configuration transfer timed out.", &context.signal).quiet(),
        )
        .await;
    if result.is_err() && !session.is_closed() {
        let frames = protocol.try_borrow_mut().map(|mut protocol| protocol.cancel()).unwrap_or_default();
        for frame in &frames {
            let _ = session.send(frame);
        }
        // An interrupted Stop owns the connection. Other failed transfers close it so a late
        // block cannot be mistaken for the next read or write's reply.
        if !hooks.operation_signal.aborted() {
            session.close(Some("The configuration transfer failed. Connect again to read the saved file."));
        }
    }
    (hooks.transferring)(None);
    drop(suspension);
    result
}

async fn download_configuration(
    context: &OperationContext,
    hooks: &ConfigurationHooks,
) -> MachineResult<FirmwareConfiguration> {
    let Some(configuration) = context.adapter.configuration() else {
        return Err(refused("This machine does not expose a configuration file."));
    };
    let protocol = Rc::new(RefCell::new(configuration.create_download()));
    transfer_file(context, &protocol, hooks).await?;
    let (bytes, advertised) = {
        let protocol = protocol.borrow();
        (protocol.bytes().to_vec(), protocol.md5().map(str::to_owned))
    };
    let revision = md5_hex(&bytes);
    if advertised.is_some_and(|md5| md5 != revision) {
        return Err(unverified("The configuration checksum does not match the machine's file."));
    }
    // A byte-order mark stays part of the text, as the device stores it.
    let content = String::from_utf8(bytes).map_err(|_| {
        MachineError::new(MachineErrorCode::Invalid, "The configuration file is not valid UTF-8 text.")
    })?;
    validate_configuration_content(&content)
        .map_err(|error| MachineError::new(MachineErrorCode::Invalid, error.0))?;
    Ok(configuration_of(configuration, content, revision, hooks.connection_id.clone(), context.now()))
}

/// A configuration as read, with the settings its text sets as the firmware reads them: a
/// setting it does not set is unknown.
fn configuration_of(
    configuration: &dyn ConfigurationProtocol,
    content: String,
    revision: String,
    connection_id: String,
    fetched_at: f64,
) -> FirmwareConfiguration {
    let mut read = FirmwareConfiguration {
        path: configuration.path().to_owned(),
        vacuum_default_power: None,
        camera_picture: None,
        content,
        revision,
        connection_id,
        fetched_at,
    };
    for setting in configuration.settings(&read.content) {
        match setting {
            ConfigurationSetting::VacuumDefaultPower(percent) => read.vacuum_default_power = Some(percent),
            ConfigurationSetting::CameraPicture(picture) => read.camera_picture = Some(picture),
        }
    }
    read
}

pub async fn read_firmware_configuration(
    context: &OperationContext,
    hooks: &ConfigurationHooks,
) -> MachineResult<FirmwareConfiguration> {
    let before =
        fresh_status(context, "Waiting for machine status before reading the configuration.").await?;
    require_admission(context, AdmissionRequest::Operation(Operation::ReadConfiguration), &before)?;
    download_configuration(context, hooks).await
}

/// Compare before writing; upload once and verify every byte through the firmware protocol.
pub async fn write_firmware_configuration(
    context: &OperationContext,
    request: &WriteConfigurationRequest,
    hooks: &ConfigurationHooks,
    sending: impl FnOnce(),
) -> MachineResult<FirmwareConfiguration> {
    let Some(configuration) = context.adapter.configuration() else {
        return Err(refused("This machine does not expose a configuration file."));
    };
    let before =
        fresh_diagnostic_status(context, "Waiting for machine status before saving the configuration.")
            .await?;
    require_admission(context, AdmissionRequest::Operation(Operation::WriteConfiguration), &before)?;
    let current = download_configuration(context, hooks).await?;
    if current.revision != request.revision {
        return Err(refused("The configuration changed on the machine. Reload it before saving your edits."));
    }
    let changed = |setting| configuration.with_setting(&current.content, setting).map_err(refused);
    let content = match &request.change {
        ConfigurationChange::Content { content } => content.clone(),
        ConfigurationChange::VacuumDefaultPower { vacuum_default_power } => {
            changed(ConfigurationSetting::VacuumDefaultPower(*vacuum_default_power))?
        }
        ConfigurationChange::CameraPicture { camera_picture } => {
            changed(ConfigurationSetting::CameraPicture(*camera_picture))?
        }
    };
    validate_configuration_content(&content)
        .map_err(|error| MachineError::new(MachineErrorCode::Invalid, error.0))?;
    if current.content == content {
        return Ok(current);
    }
    let ready =
        fresh_diagnostic_status(context, "Waiting for machine status before writing the configuration.")
            .await?;
    require_admission(context, AdmissionRequest::Operation(Operation::WriteConfiguration), &ready)?;
    let bytes: Arc<[u8]> = Arc::from(content.as_bytes());
    let revision = md5_hex(&bytes);
    let protocol = Rc::new(RefCell::new(configuration.create_upload(bytes, &revision)));
    sending();
    transfer_file(context, &protocol, hooks).await.map_err(|error| {
        unverified(format!(
            "{} The saved configuration is unverified; read it again before making another change.",
            error.message
        ))
    })?;
    Ok(configuration_of(configuration, content, revision, current.connection_id, context.now()))
}
