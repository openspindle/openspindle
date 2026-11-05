//! The pages, and what more than one of them shows.

pub mod camera_view;
pub mod design;
pub mod device;
pub mod home;
pub mod job;
pub mod prepare;

use egui::{Id, Ui};
use openspindle_present::{DeviceCardVm, IconId, MediaVm};

use crate::Intents;
use crate::theme::space;
use crate::widgets::{self, MediaCard};

/// A page's padding: every page's content sits this far in.
pub const PAGE_PADDING: f32 = space::S5;

/// The device card atop the Prepare sidebar and the Job details: the
/// machine's picture (the Cpu icon without one), its name and host, a chevron at the end; a click
/// opens the Connect dialog.
pub fn device_card(ui: &mut Ui, id: Id, vm: &DeviceCardVm, out: &mut Intents) {
    let media = match &vm.picture {
        Some(picture) => MediaVm::Image(picture.clone()),
        None => MediaVm::Icon(IconId::Cpu),
    };
    let card = MediaCard {
        media: &media,
        title: vm.name.as_deref().unwrap_or(vm.placeholder),
        placeholder: vm.name.is_none(),
        description: vm.description.as_deref(),
        chevron: true,
    };
    widgets::media_card(ui, id, &card, &vm.action, out);
}

/// A page that waits for `vm` (a project being opened): the work, a third of the way down.
pub fn loading(ui: &mut Ui, vm: &openspindle_present::LoadingVm) {
    ui.add_space(ui.available_height() / 3.0);
    widgets::loading(ui, vm);
}
