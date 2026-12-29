//! What the machine stores: its anchors, and its configuration file, read and saved.

use std::cell::Cell;
use std::rc::Rc;

use openspindle_machine_contract::anchors::{WriteAnchorsRequest, WriteAnchorsResult};
use openspindle_machine_contract::command_rules::{AdmissionRequest, Operation};
use openspindle_machine_contract::configuration::{
    FirmwareConfiguration, WriteConfigurationRequest, WriteConfigurationResult,
};
use openspindle_machine_contract::snapshot::{ActivityKind, AnchorsState};

use crate::core::abort::AbortSignal;
use crate::core::errors::{MachineError, MachineErrorCode, MachineResult, cancelled, refused};
use crate::core::operations::configuration::{
    ConfigurationHooks, TransferCancel, read_firmware_configuration, write_firmware_configuration,
};
use crate::core::operations::writes::write_anchor_configuration;

use super::{MachineController, message};

impl MachineController {
    /// Stores anchor positions in the machine's configuration and reads them back: never while
    /// a program runs, and never retried. Once a setting of its own anchors was sent, a failure
    /// leaves the stored anchors unknown until they are read again; a write of the anchors its
    /// user added alone leaves what was read, as the next write reads their places again. The
    /// machine's own moves use its own anchors after it restarts.
    pub async fn write_anchors(
        self: &Rc<Self>,
        request: WriteAnchorsRequest,
    ) -> MachineResult<WriteAnchorsResult> {
        request.validate().map_err(|invalid| MachineError::new(MachineErrorCode::Invalid, invalid.0))?;
        // The chain refuses the write outright while a program runs; it never waits.
        self.admit_now(AdmissionRequest::Operation(Operation::WriteAnchors))?;
        let controller = self.clone();
        self.operate(ActivityKind::Anchors, "Writing anchors", move |context| async move {
            let sent = Rc::new(Cell::new(false));
            let written = {
                let sent = sent.clone();
                write_anchor_configuration(&context, &request, move || sent.set(true)).await
            };
            match written {
                Ok(value) => {
                    controller.state.borrow_mut().anchors =
                        AnchorsState { value: Some(value.clone()), reading: false, error: None };
                    let after_restart = controller
                        .adapter
                        .anchors()
                        .and_then(|anchors| anchors.write())
                        .is_some_and(|write| write.after_restart());
                    if after_restart {
                        controller.mark_restart_needed(&context.session);
                    }
                    Ok(WriteAnchorsResult { anchors: value, after_restart })
                }
                Err(error) => {
                    if sent.get() {
                        controller.state.borrow_mut().anchors = AnchorsState {
                            value: None,
                            reading: false,
                            error: Some(format!(
                                "{} Read the anchors to see what the machine stores.",
                                message(&error)
                            )),
                        };
                    }
                    Err(error)
                }
            }
        })
        .await
    }

    pub async fn read_configuration(
        self: &Rc<Self>,
        signal: Option<AbortSignal>,
    ) -> MachineResult<FirmwareConfiguration> {
        if signal.as_ref().is_some_and(AbortSignal::aborted) {
            return Err(cancelled());
        }
        self.admit_now(AdmissionRequest::Operation(Operation::ReadConfiguration))?;
        let controller = self.clone();
        self.operate(ActivityKind::Configuration, "Reading configuration", move |context| async move {
            let operation_signal = context.signal.clone();
            let context = match &signal {
                Some(signal) => context.with_signal(signal),
                None => context,
            };
            let hooks = ConfigurationHooks {
                operation_signal,
                connection_id: controller.connection_id().unwrap_or_default(),
                transferring: controller.transferring(),
            };
            read_firmware_configuration(&context, &hooks).await
        })
        .await
    }

    pub async fn write_configuration(
        self: &Rc<Self>,
        request: WriteConfigurationRequest,
    ) -> MachineResult<WriteConfigurationResult> {
        request.validate().map_err(|invalid| MachineError::new(MachineErrorCode::Invalid, invalid.0))?;
        self.admit_now(AdmissionRequest::Operation(Operation::WriteConfiguration))?;
        if self.connection_id().as_deref() != Some(request.connection_id.as_str()) {
            return Err(refused("The machine connection changed. Read its configuration before saving."));
        }
        let controller = self.clone();
        self.operate(ActivityKind::Configuration, "Saving configuration", move |context| async move {
            let hooks = ConfigurationHooks {
                operation_signal: context.signal.clone(),
                connection_id: controller.connection_id().unwrap_or_default(),
                transferring: controller.transferring(),
            };
            let saved = {
                let controller = controller.clone();
                move || {
                    // Whole-file editing can change anchors too. A later anchor read must refresh them.
                    {
                        let mut state = controller.state.borrow_mut();
                        state.anchors = AnchorsState { value: None, reading: false, error: None };
                        state.auto_reads.read_anchors_again();
                    }
                    controller.publish();
                }
            };
            let configuration = write_firmware_configuration(&context, &request, &hooks, saved).await?;
            let after_restart =
                controller.adapter.configuration().is_some_and(|configuration| configuration.after_restart());
            if after_restart {
                controller.mark_restart_needed(&context.session);
            }
            Ok(WriteConfigurationResult { configuration, after_restart })
        })
        .await
    }

    /// Lets an operation tell the controller which transfer is in flight, which Stop cancels.
    pub(super) fn transferring(&self) -> Rc<dyn Fn(Option<TransferCancel>)> {
        let controller = self.me.clone();
        Rc::new(move |protocol| {
            if let Some(controller) = controller.upgrade() {
                controller.state.borrow_mut().transfer = protocol;
            }
        })
    }
}
