//! The sidebar device card, and the machine pictures it and the Connect
//! dialog show.

use openspindle_app::{AppState, Dialog, ShellCmd};
use openspindle_ports::MachineDefinitionOutline;

use super::{action, shell};
use crate::ImageVm;
use crate::icon::IconId;
use crate::image::image_vm;
use crate::vm::DeviceCardVm;

pub(super) fn vm(state: &AppState) -> DeviceCardVm {
    let connection = &state.machine.snapshot.connection;
    let device = connection.device.as_ref();
    let label = device.map_or("Select Machine", |device| device.name.as_str());
    let action = action(state, label, shell(ShellCmd::OpenDialog(Dialog::Connect)));
    DeviceCardVm {
        name: device.map(|device| device.name.clone()),
        placeholder: "Select Machine",
        description: device.map(|device| format!("{}:{}", device.host, device.port)),
        picture: device.and_then(|device| picture(state, Some(&device.model))),
        action,
    }
}

/// A machine as its machine definition pictures it (`DevicePicture`): the machine definition of the model it reports, or for a
/// device that has reported none (found on the network) the machine definition a new workspace starts from.
/// None without a machine definition or a picture: the Cpu icon stands in.
pub(super) fn picture(state: &AppState, model: Option<&str>) -> Option<ImageVm> {
    let kits = &state.workspace.outline.definitions;
    let kit = match model {
        Some(model) => kits.iter().find(|kit| kit.device_models.iter().any(|m| m == model)),
        None => kits.first(),
    };
    let key = kit.and_then(|kit: &MachineDefinitionOutline| kit.image.as_deref())?;
    Some(image_vm(state, key, IconId::Cpu))
}
