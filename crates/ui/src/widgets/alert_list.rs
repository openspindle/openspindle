//! A list inside an alert: its lines led by bullets, in the alert's description colour,
//! `space::S1` apart.

use egui::{Label, RichText, Ui};

use super::alert::{AlertVariant, alert_colours};
use crate::theme::{self, line, space};

/// `lines` as a bulleted list in a `variant` alert's description colour; [`super::bullet_list`]
/// is the muted list outside an alert.
pub fn alert_bullets<'a>(ui: &mut Ui, variant: AlertVariant, lines: impl IntoIterator<Item = &'a str>) {
    let t = theme::tokens(ui.ctx());
    let (_, colour) = alert_colours(&t, variant);
    let text = |text: &str| {
        RichText::new(text)
            .font(theme::regular(theme::size::XS))
            .color(colour)
            .line_height(Some(line::XS_RELAXED))
    };
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = space::S1;
        for line in lines {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = space::S2;
                ui.label(text("•"));
                ui.add(Label::new(text(line)).wrap());
            });
        }
    });
}
