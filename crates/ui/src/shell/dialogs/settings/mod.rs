//! The Settings dialog: a page per subject, picked in its sidebar
//! (General, PCB, and Privacy where errors can be reported), the page's title above it; the host draws the close button at the
//! corner. Changes apply at once. General holds the Z1 Simulator switch.

mod general;
mod pcb;
mod privacy;
mod simulator;

use egui::{Id, ScrollArea, Ui};
use openspindle_present::{SettingsPage, SettingsVm};

use super::{SidebarPage, just_opened, sidebar_layout, sidebar_page};
use crate::theme::space;
use crate::{Intents, ids};

pub fn show(ui: &mut Ui, vm: &SettingsVm, out: &mut Intents) {
    // The page picked last while the dialog stays open; the first when it opens.
    let key = Id::unique(ids::SETTINGS);
    if just_opened(ui) {
        ui.data_mut(|d| d.remove::<SettingsPage>(key));
    }
    let kept = ui.data(|d| d.get_temp::<SettingsPage>(key));
    let active = kept.and_then(|page| vm.pages.iter().position(|p| p.page == page)).unwrap_or(0);
    let pages: Vec<SidebarPage<'_>> =
        vm.pages.iter().map(|page| SidebarPage { icon: page.icon, label: page.label }).collect();
    let (clicked, page_rect) = sidebar_layout(ui, vm.title, &pages, active);
    let Some(page) = vm.pages.get(clicked.unwrap_or(active)) else { return };
    ui.data_mut(|d| d.insert_temp(key, page.page));
    let mut main = sidebar_page(ui, page_rect, page.label);
    ScrollArea::vertical().id_salt(key.with("page")).auto_shrink([false, false]).show(&mut main, |ui| {
        // The fields, `space::S4` apart.
        ui.spacing_mut().item_spacing.y = space::S4;
        match page.page {
            SettingsPage::General => {
                general::show(ui, &vm.general, &vm.simulator, out);
            }
            SettingsPage::Pcb => pcb::show(ui, &vm.pcb, out),
            SettingsPage::Privacy => {
                if let Some(privacy) = &vm.privacy {
                    privacy::show(ui, privacy, out);
                }
            }
        }
    });
}
