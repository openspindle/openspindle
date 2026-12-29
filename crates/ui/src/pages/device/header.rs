//! The Machine page's header: the machine's picture, name and host; Connect, Unlock (in alarm),
//! Reset and Stop; and the alerts under them.

use egui::{Align, Layout, RichText, Sense, Ui, Vec2};
use openspindle_present::DeviceHeaderVm;

use crate::Intents;
use crate::theme::{self, space};
use crate::widgets::{ButtonVariant, MediaLook, action_button, alert_vm, muted, paint_media};

/// The machine's picture, as tall as its name and host.
const PICTURE: f32 = theme::media::MD;

pub fn show(ui: &mut Ui, vm: &DeviceHeaderVm, out: &mut Intents) {
    let t = theme::tokens(ui.ctx());
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = space::S3;
        if let Some(picture) = &vm.picture {
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(PICTURE), Sense::hover());
            paint_media(ui.painter(), rect, picture, MediaLook::new(ui.ctx(), t.background));
        }
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = space::S1;
            ui.label(RichText::new(&vm.name).font(theme::regular(theme::size::BASE)).color(t.foreground));
            if let Some(host) = &vm.host {
                muted(ui, host);
            }
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = space::S2;
            action_button(ui, &vm.stop, ButtonVariant::Stop, out);
            action_button(ui, &vm.reset, ButtonVariant::Outline, out);
            if let Some(unlock) = &vm.unlock {
                action_button(ui, unlock, ButtonVariant::Outline, out);
            }
            action_button(ui, &vm.connection, ButtonVariant::Outline, out);
        });
    });
    for alert in &vm.alerts {
        alert_vm(ui, alert, out);
    }
}
