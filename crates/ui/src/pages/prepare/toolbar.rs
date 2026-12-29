//! The Prepare toolbar: the tools that act on the 3D view's selection, icon only, named in their
//! tooltips: a small card centred at the view's top, Move
//! and Lock, then Probing and PCB, then Check Design Rules and Project Settings, separated by
//! rules; and the design rule results card at the view's top right, below the view cube.

use egui::{Align, Area, Id, Layout, Order, Rect, Ui, UiBuilder, Vec2};
use openspindle_app::ViewportId;
use openspindle_present::{BadgeVm, IconId, PrepareToolbarVm};

use crate::shell::dialogs::design_rules;
use crate::theme::{self, ControlSize, OVERLAY_INSET, space, width};
use crate::widgets::{self, CardSize};
use crate::{Intents, ids, viewport};

/// A toolbar button (`size="icon"`).
const BUTTON: ControlSize = ControlSize::Default;
/// The card's padding and the gap between its buttons.
const PADDING: f32 = space::S1;
/// How far a count reaches out past its button's top and right: less than the card's padding
/// and the gap to the next button.
const COUNT_OUT: f32 = space::S0_5;
/// The results card's width.
const RESULTS_WIDTH: f32 = width::CARD;
/// The toolbar's size last frame, to centre it before it is laid out; salted from the view's id.
const SIZE: &str = "prepare.toolbar.size";

/// The toolbar over the view `viewport`.
pub fn show(ui: &mut Ui, viewport: ViewportId, vm: &PrepareToolbarVm, out: &mut Intents) {
    let view = ui.max_rect();
    let size_id = Id::unique(ids::VIEWPORT).with(viewport).with(SIZE);
    let size = ui.data(|d| d.get_temp::<Vec2>(size_id)).unwrap_or(Vec2::ZERO);
    let at = egui::pos2(view.center().x - size.x / 2.0, view.top() + OVERLAY_INSET);
    let mut bar = ui.new_child(
        UiBuilder::new().max_rect(Rect::from_min_size(at, size)).layout(Layout::left_to_right(Align::Center)),
    );
    let t = theme::tokens(bar.ctx());
    let id = |salt: &str| Id::unique(ids::VIEWPORT).with("prepare_toolbar").with(salt);
    // A card without a shadow, as the toolbar's (`Card`).
    let shown = widgets::card_frame(&t, PADDING)
        .show(&mut bar, |ui| {
            ui.spacing_mut().item_spacing.x = PADDING;
            widgets::action_icon(ui, id("move"), IconId::Move, &vm.move_tool, out);
            widgets::action_icon(ui, id("lock"), IconId::Lock, &vm.lock_tool, out);
            widgets::separator_vertical(ui, BUTTON.height());
            widgets::action_icon(ui, id("probing"), IconId::Crosshair, &vm.probing, out);
            widgets::action_icon(ui, id("pcb"), IconId::CircuitBoard, &vm.pcb, out);
            widgets::separator_vertical(ui, BUTTON.height());
            let check = widgets::action_icon(ui, id("check"), IconId::ShieldCheck, &vm.check, out);
            if let Some(badge) = &vm.check_badge {
                count_badge(ui, check.rect, badge);
            }
            widgets::action_icon(ui, id("settings"), IconId::Settings2, &vm.settings, out);
        })
        .response
        .rect
        .size();
    if shown != size {
        ui.data_mut(|d| d.insert_temp(size_id, shown));
        ui.ctx().request_repaint();
    }
    // In a narrow view the bar can reach the cube's corner.
    viewport::keep_clear_of_cube(ui.ctx(), viewport, Rect::from_min_size(at, shown));

    if let Some(results) = &vm.results {
        // Below the view cube, where it is this frame (`Card size="sm" shadow-lg`).
        let top = viewport::cube_rect(ui.ctx(), viewport, view).bottom() + space::S2;
        let at = egui::pos2(view.right() - OVERLAY_INSET - RESULTS_WIDTH, top);
        let height = (view.bottom() - OVERLAY_INSET - top).max(0.0);
        let room = widgets::frame_room(&widgets::overlay_frame(&t, CardSize::Small.padding()));
        let area = Area::new(Id::unique(ids::VIEWPORT).with("design_rules.card"))
            .order(Order::Foreground)
            .fixed_pos(at)
            .constrain(false);
        widgets::overlay_card(ui.ctx(), area, CardSize::Small, Some(RESULTS_WIDTH), |ui| {
            egui::ScrollArea::vertical()
                .id_salt(Id::unique(ids::VIEWPORT).with("design_rules"))
                .max_height((height - room.y).max(0.0))
                .auto_shrink([false, false])
                .show(ui, |ui| design_rules::results(ui, results, out));
        });
        // Escape closes the card, unless a field, a menu or a dialog has the keys.
        let escape = ui.ctx().input(|i| i.key_pressed(egui::Key::Escape));
        if escape && viewport::keys_free(ui.ctx()) {
            out.extend(results.close.commands().cloned());
        }
    }
}

/// A count pinned to a button's top right corner, overlapping it a little, as a notification
/// count is: painted over the button without changing its size, inside the toolbar's card.
fn count_badge(ui: &Ui, button: Rect, vm: &BadgeVm) {
    let size = widgets::count_size(ui, &vm.label);
    let at =
        Rect::from_min_size(egui::pos2(button.right() + COUNT_OUT - size.x, button.top() - COUNT_OUT), size);
    widgets::paint_count_vm(ui, at, vm);
}
