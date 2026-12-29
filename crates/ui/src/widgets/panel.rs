//! An inspector panel: its title bar at the top, which stays where it is, and its fields under
//! it, which scroll.

use egui::{Align, Id, Label, Layout, RichText, ScrollArea, Sense, Ui, UiBuilder, Vec2};

use crate::theme::{self, CONTROL_HEIGHT, space};

/// A panel's padding at its sides and foot, and the title's inset.
pub const PANEL_PADDING: f32 = space::S4;
/// Space between a panel's groups.
pub const GROUP_GAP: f32 = space::S4;
/// Space between a group's fields.
pub const FIELD_GAP: f32 = space::S3;
/// Space between the title bar and the first field.
const TITLE_GAP: f32 = space::S2;

/// An inspector panel as wide as `ui`: `title` in its title bar, a control high at the top, then
/// what `add` draws, padded and `gap` apart, in a scroll area named `id` as tall as it needs up
/// to the room `ui` has. The title bar stays while the fields scroll under it.
pub fn inspector_panel<R>(ui: &mut Ui, id: Id, title: &str, gap: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        title_bar(ui, title);
        let margin = theme::pad_edges(PANEL_PADDING, PANEL_PADDING, TITLE_GAP, PANEL_PADDING);
        ScrollArea::vertical()
            .id_salt(id)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                egui::Frame::new()
                    .inner_margin(margin)
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = gap;
                        add(ui)
                    })
                    .inner
            })
            .inner
    })
    .inner
}

/// The title bar: `title` (medium, at `size::SM`) cut to its room, centred on a control's
/// height, inset the panel's padding. A pane that is not an inspector panel but titles what it
/// shows (the tool library's editor) uses it too.
pub fn title_bar(ui: &mut Ui, title: &str) {
    let t = theme::tokens(ui.ctx());
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), CONTROL_HEIGHT), Sense::hover());
    let inner = rect.shrink2(Vec2::new(PANEL_PADDING, 0.0));
    let mut bar = ui.new_child(UiBuilder::new().max_rect(inner).layout(Layout::left_to_right(Align::Center)));
    let rich = RichText::new(title).font(theme::medium(theme::size::SM)).color(t.foreground);
    bar.add(Label::new(rich).truncate());
}

/// What `add` draws with no gap between its items (a stack of rows that touch), the width of `ui`.
pub fn stack<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        add(ui)
    })
    .inner
}
