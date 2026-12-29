//! A search field (a search icon at its start, muted, the text after it): what is
//! typed, kept while it has focus, handed back as it changes.

use egui::{Id, Rect, TextEdit, Ui, Vec2};
use openspindle_present::{IconId, TextFieldVm};

use super::lucide::paint_lucide;
use crate::Intents;
use crate::theme::{self, CONTROL_HEIGHT, icon, space};

/// The search field named `id` showing `query`, `placeholder` while it is empty; the query when
/// it was changed this frame.
pub fn search_field(ui: &mut Ui, id: Id, query: &str, placeholder: &str) -> Option<String> {
    let t = theme::tokens(ui.ctx());
    let mut text = query.to_owned();
    let response = ui.add(
        TextEdit::singleline(&mut text)
            .id(id)
            .font(theme::regular(theme::size::XS))
            .desired_width(ui.available_width())
            .min_size(Vec2::new(0.0, CONTROL_HEIGHT))
            .margin(theme::pad_edges(space::S2 + icon::MD + space::S1_5, space::S2, 0.0, 0.0))
            .align(egui::Align2::LEFT_CENTER)
            .hint_text(placeholder),
    );
    let at = Rect::from_center_size(
        egui::pos2(response.rect.left() + space::S2 + icon::MD / 2.0, response.rect.center().y),
        Vec2::splat(icon::MD),
    );
    paint_lucide(ui.painter(), at, IconId::Search, t.muted_foreground);
    (response.changed() && text != query).then_some(text)
}

/// `vm`'s search field named `id`, enabled as it says: each change pushes what the view model
/// makes of it, as it is typed.
pub fn search_text(ui: &mut Ui, id: Id, vm: &TextFieldVm, out: &mut Intents) -> egui::Response {
    let shown = ui.add_enabled_ui(vm.enabled(), |ui| search_field(ui, id, &vm.value, &vm.placeholder));
    if let Some(command) = shown.inner.and_then(|text| vm.command(&text)) {
        out.push(command);
    }
    shown.response
}
