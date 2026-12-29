//! The eye in a 3D view's left toolbar and the Visibility panel it opens beside the bar: a table
//! with a row a kind of thing the view draws (All first where there are several), its Show,
//! Transparent and Hide choices and its Auto checkbox. Each control emits the command its view
//! model carries.

use egui::{Id, RectAlign, Ui, Vec2};
use openspindle_present::{IconId, VisibilityVm};

use super::toolbar::POPOVER_GAP;
use crate::theme::width;
use crate::{Intents, ids, widgets};

/// The eye in the view `view`'s toolbar, pressed while its panel is open beside the bar (as the
/// visual-style menu opens).
pub fn show(ui: &mut Ui, view: Id, vm: &VisibilityVm, out: &mut Intents) {
    let id = Id::unique(ids::VIEWER_VISIBILITY).with(view);
    // The panel's id, as `Popup::default_response_id` makes it from the button's.
    let open = egui::Popup::is_id_open(ui.ctx(), id.with("popup"));
    let button = widgets::toolbar_button(ui, id, IconId::Eye, vm.label, open);
    widgets::popover_aligned(
        &button,
        width::POPOVER,
        RectAlign::RIGHT_START,
        RectAlign::RIGHT_END,
        POPOVER_GAP,
        |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            widgets::table(ui, id.with("table"), &vm.table, out);
        },
    );
}
