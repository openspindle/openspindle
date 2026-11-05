//! The Open-Source Licenses (P25): what the app bundles (icons, fonts) with each licence's text,
//! and the Rust crates it is built from with theirs.

use std::sync::LazyLock;

use egui::{Align, Id, Layout, RichText, Ui, Vec2};
use openspindle_present::LicensesVm;

use super::{body_scroll, header};
use crate::theme::{line, space};
use crate::widgets::{self, BadgeVariant, ButtonSize, ButtonVariant, CardSize};
use crate::{Intents, ids, theme};

const LUCIDE: &str = include_str!("../../widgets/lucide/LICENSE");
const SPACE_GROTESK: &str = include_str!("../../../../../assets/fonts/OFL-SpaceGrotesk.txt");
const SPACE_MONO: &str = include_str!("../../../../../assets/fonts/OFL-SpaceMono.txt");
/// The crates the app is built from, one "name version licence" per line: the macOS (aarch64)
/// build's graph, as its header says how it is made (the other targets' crates are not in the
/// offline cache).
const CRATES: &str = include_str!("licenses_crates.txt");

/// [`CRATES`] read once: name, version and licence.
static CRATE_ROWS: LazyLock<Vec<(&'static str, &'static str, &'static str)>> = LazyLock::new(|| {
    CRATES
        .lines()
        .filter(|line| !line.starts_with('#') && !line.trim().is_empty())
        .filter_map(|line| {
            let mut parts = line.splitn(3, ' ');
            Some((parts.next()?, parts.next()?, parts.next()?))
        })
        .collect()
});

pub fn show(ui: &mut Ui, vm: &LicensesVm, _out: &mut Intents) {
    header(ui, vm.title, None);
    let id = Id::unique(ids::DIALOG).with("licenses");
    body_scroll(ui, id, |ui| {
        ui.spacing_mut().item_spacing.y = space::S2;
        section(ui, vm.icons);
        asset(ui, id.with("lucide"), vm, "Lucide", "ISC", LUCIDE);
        section(ui, vm.fonts);
        asset(ui, id.with("space-grotesk"), vm, "Space Grotesk", "OFL-1.1", SPACE_GROTESK);
        asset(ui, id.with("space-mono"), vm, "Space Mono", "OFL-1.1", SPACE_MONO);
        section(ui, vm.crates);
        let rows = &*CRATE_ROWS;
        widgets::card(ui, CardSize::Small, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = space::S1;
            for (name, version, licence) in rows {
                crate_row(ui, name, version, licence);
            }
        });
    });
}

/// A crate: its name and version at the start, its licence at the end, one line.
fn crate_row(ui: &mut Ui, name: &str, version: &str, licence: &str) {
    let t = theme::tokens(ui.ctx());
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), line::XS), egui::Sense::hover());
    let painter = ui.painter();
    let font = theme::regular(theme::size::XS);
    let start = rect.left_center();
    let name = painter.text(start, egui::Align2::LEFT_CENTER, name, font.clone(), t.foreground);
    let at = egui::pos2(name.right() + space::S1_5, rect.center().y);
    painter.text(at, egui::Align2::LEFT_CENTER, version, theme::mono(theme::size::XS), t.muted_foreground);
    painter.text(rect.right_center(), egui::Align2::RIGHT_CENTER, licence, font, t.muted_foreground);
}

/// A part's heading, in the muted colour.
fn section(ui: &mut Ui, text: &str) {
    widgets::muted(ui, text);
}

/// A bundled asset: its name and licence, the licence's text shown on demand.
fn asset(ui: &mut Ui, id: Id, vm: &LicensesVm, name: &str, licence: &str, text: &str) {
    let t = theme::tokens(ui.ctx());
    let mut open = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
    widgets::card(ui, CardSize::Small, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(RichText::new(name).font(theme::medium(theme::size::SM)).color(t.card_foreground));
            widgets::badge(ui, licence, BadgeVariant::Secondary);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let label = match open {
                    true => vm.hide,
                    false => vm.show,
                };
                if widgets::button_with(ui, label, None, ButtonVariant::Ghost, ButtonSize::Sm).clicked() {
                    open = !open;
                }
            });
        });
        if open {
            let text =
                RichText::new(text.trim_end()).font(theme::mono(theme::size::XXS)).color(t.muted_foreground);
            ui.add(egui::Label::new(text).wrap());
        }
    });
    ui.data_mut(|d| d.insert_temp(id, open));
}
