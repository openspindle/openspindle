//! The Connect dialog: the devices found on the network, the connected one among them, and
//! connecting by IP address.

use egui::{Align, Id, Layout, Rect, ScrollArea, Sense, Ui, Vec2};
use openspindle_present::{ConnectProblems, ConnectVm, DeviceRowVm, HostPort, IconId, ImageVm};

use super::{footer_row, header, just_opened};
use crate::theme::{ControlSize, space};
use crate::widgets::{
    self, ButtonSize, ButtonVariant, CardSize, Control, Submitted, action_button, action_button_sized,
    error_text, legend, muted, submit_button, text_input,
};
use crate::{Intents, ids, theme};

/// The devices' height: the list scrolls beyond it, and the dialog keeps its size while a search
/// runs and when it ends.
const LIST_HEIGHT: f32 = 256.0;
/// The port field's width.
const PORT_WIDTH: f32 = 96.0;
/// A device's picture and the Cpu icon without one.
const MEDIA: f32 = theme::media::MD;
const CPU_ICON: f32 = theme::icon::TILE;

fn key() -> Id {
    Id::unique(ids::DIALOG).with("connect")
}

pub fn show(ui: &mut Ui, vm: &ConnectVm, out: &mut Intents) {
    if just_opened(ui) {
        ui.data_mut(|d| d.remove::<Form>(key().with("form")));
    }
    header(ui, vm.title, None);
    network(ui, vm, out);
    manual(ui, vm, out);
    if let Some(error) = &vm.error {
        error_text(ui, error);
    }
}

/// "Machines" with Find Machines at its end, then the machines found, or that there are none, in
/// a list of a fixed height.
fn network(ui: &mut Ui, vm: &ConnectVm, out: &mut Intents) {
    ui.vertical(|ui| {
        // The fields under the legend.
        ui.spacing_mut().item_spacing.y = space::S3;
        let search = ControlSize::Sm;
        ui.allocate_ui_with_layout(
            Vec2::new(ui.available_width(), search.height()),
            Layout::left_to_right(Align::Center),
            |ui| {
                legend(ui, None, vm.network_title, None);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    action_button_sized(ui, &vm.search, ButtonVariant::Ghost, search, 0.0, out);
                });
            },
        );
        let size = Vec2::new(ui.available_width(), LIST_HEIGHT);
        ui.allocate_ui_with_layout(size, Layout::top_down(Align::Min), |ui| {
            ui.set_min_size(size);
            match (&vm.searching, &vm.empty) {
                (Some(searching), _) => {
                    crate::widgets::loading(ui, searching);
                }
                (None, Some(empty)) => {
                    ui.vertical_centered(|ui| {
                        ui.add_space(space::S6);
                        muted(ui, &empty.title);
                    });
                }
                (None, None) => {
                    ScrollArea::vertical().id_salt(key().with("devices")).max_height(LIST_HEIGHT).show(
                        ui,
                        |ui| {
                            ui.spacing_mut().item_spacing.y = space::S2;
                            for device in &vm.devices {
                                ui.push_id(&device.id, |ui| device_row(ui, device, out));
                            }
                        },
                    );
                }
            }
        });
    });
}

/// A device (a small card): its picture, name and where it is, its action at the end.
fn device_row(ui: &mut Ui, row: &DeviceRowVm, out: &mut Intents) {
    let t = theme::tokens(ui.ctx());
    widgets::card(ui, CardSize::Small, |ui| {
        ui.set_width(ui.available_width());
        ui.allocate_ui_with_layout(
            Vec2::new(ui.available_width(), MEDIA),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing.x = space::S3;
                let (media, _) = ui.allocate_exact_size(Vec2::splat(MEDIA), Sense::hover());
                picture(ui, media, row.picture.as_ref());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    action_button(ui, &row.action, ButtonVariant::Outline, out);
                    ui.with_layout(Layout::top_down(Align::Min), |ui| {
                        // The name and place centred on the picture (`space::S1` apart).
                        let name_font = theme::medium(theme::size::SM);
                        let place_font = theme::regular(theme::size::XS);
                        let lines = ui.fonts_mut(|f| f.row_height(&name_font) + f.row_height(&place_font));
                        ui.add_space(((MEDIA - lines - space::S1) / 2.0).max(0.0));
                        ui.spacing_mut().item_spacing.y = space::S1;
                        let name = egui::RichText::new(&row.name).font(name_font).color(t.card_foreground);
                        ui.add(egui::Label::new(name).truncate());
                        let place =
                            egui::RichText::new(&row.description).font(place_font).color(t.muted_foreground);
                        ui.add(egui::Label::new(place).truncate());
                    });
                });
            },
        );
    });
}

/// A machine's picture in `rect`, the Cpu icon without one.
fn picture(ui: &Ui, rect: Rect, picture: Option<&ImageVm>) {
    let t = theme::tokens(ui.ctx());
    ui.painter().rect_filled(rect, t.radius.md, t.muted);
    match picture {
        Some(picture) => widgets::paint_image(ui.painter(), rect, picture),
        None => {
            let icon = Rect::from_center_size(rect.center(), Vec2::splat(CPU_ICON));
            widgets::paint_lucide(ui.painter(), icon, IconId::Cpu, t.foreground);
        }
    }
}

/// The IP address form while the dialog is open: the address and port typed, and whether Connect
/// found something wrong in them (their messages show from then on).
#[derive(Clone, Default)]
struct Form {
    typed: HostPort,
    checked: bool,
}

/// The address and port, each with its message once Connect found it wrong, and Connect.
fn manual(ui: &mut Ui, vm: &ConnectVm, out: &mut Intents) {
    let id = key().with("form");
    let mut form = ui.data(|d| d.get_temp::<Form>(id)).unwrap_or_default();
    let fields = vm.connect.availability();
    let problems = match form.checked {
        true => vm.problems(&form.typed),
        false => ConnectProblems::default(),
    };
    let mut submit = false;
    let mut pressed = Submitted::default();
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = space::S3;
        widgets::field_row(ui, vm.host_label, None, Control::Fill, |ui| {
            let edit = widgets::gated_ui(ui, fields, |ui| {
                let host = &mut form.typed.host;
                text_input(ui, Id::unique(ids::CONNECT_HOST), host, vm.host_placeholder)
            });
            submit |= edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        });
        if let Some(problem) = problems.host {
            error_text(ui, problem);
        }
        widgets::field_row(ui, vm.port_label, None, Control::Fixed(PORT_WIDTH), |ui| {
            let edit = widgets::gated_ui(ui, fields, |ui| {
                text_input(ui, Id::unique(ids::CONNECT_PORT), &mut form.typed.port, &vm.port_placeholder)
            });
            submit |= edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        });
        if let Some(problem) = problems.port {
            error_text(ui, problem);
        }
        footer_row(
            ui,
            |_| {},
            |ui| {
                let style = (ButtonVariant::Default, ButtonSize::Default);
                pressed = submit_button(ui, &vm.connect, &form.typed, style, submit, out);
            },
        );
    });
    // Pressed with something wrong in the fields, their messages show.
    if pressed.pressed {
        form.checked = !pressed.sent;
    }
    ui.data_mut(|d| d.insert_temp(id, form));
}
