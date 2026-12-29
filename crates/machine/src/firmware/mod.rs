//! Firmware adapters: what each controller family says on the wire (firmware/).

pub mod adapter;
pub mod makera;

use adapter::FirmwareAdapter;

/// Supporting another controller family is a new adapter here; the core and UI stay unchanged.
pub fn firmware_adapters() -> [&'static dyn FirmwareAdapter; 1] {
    [makera::adapter()]
}

pub fn default_firmware() -> &'static dyn FirmwareAdapter {
    makera::adapter()
}

/// The adapter of a firmware family by its id, as a host preparing programs elsewhere names it.
pub fn firmware_adapter(id: &str) -> Option<&'static dyn FirmwareAdapter> {
    firmware_adapters().into_iter().find(|adapter| adapter.id() == id)
}
