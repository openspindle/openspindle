//! The view-options bar at the left of a 3D view: zoom in and out, fit, the
//! visual style, in a model's view the Selection Filters, and the eye opening the Visibility panel (`visibility.rs`), then, while the log
//! level is Debug or Trace, the lighting debug panel's button (`lighting.rs`); the view cube
//! turns the view. View options only; each button emits the command its view model carries.

use egui::{Id, Rect, RectAlign, Ui, Vec2};
use openspindle_present::{IconId, ViewerToolbarVm, VisibilityVm};

use super::{lighting, visibility};
use crate::theme::{CONTROL_HEIGHT, space, stroke};
use crate::widgets::{self, MenuTrigger, action_icon};
use crate::{Intents, ids, theme};

/// The bar's padding and the gap between its buttons (`Card gap-1 p-1`).
const PADDING: f32 = space::S1;
/// How far a menu or a panel opens beside the bar (`sideOffset={4}`).
pub(super) const POPOVER_GAP: f32 = space::S1;

/// The bar for the view `view` (`area` its rect), its eye showing `shows`.
pub fn show(
    ui: &mut Ui,
    view: Id,
    area: Rect,
    vm: &ViewerToolbarVm,
    shows: &VisibilityVm,
    out: &mut Intents,
) {
    let t = theme::tokens(ui.ctx());
    let id = |name: &str| Id::unique(ids::VIEWER_TOOLBAR).with(view).with(name);
    widgets::card_frame(&t, PADDING).show(ui, |ui| {
        ui.spacing_mut().item_spacing = Vec2::splat(PADDING);
        ui.vertical(|ui| {
            action_icon(ui, id("zoom_in"), IconId::Plus, &vm.zoom_in, out);
            action_icon(ui, id("zoom_out"), IconId::Minus, &vm.zoom_out, out);
            action_icon(ui, id("fit"), IconId::Maximize, &vm.fit, out);
            ui.allocate_ui(Vec2::new(CONTROL_HEIGHT, stroke::BORDER), widgets::separator);
            style_menu(ui, Id::unique(ids::VISUAL_STYLE_MENU).with(view), vm, out);
            if let Some(filters) = &vm.selection_filters {
                widgets::action_menu_button(
                    ui,
                    Id::unique(ids::SELECTION_FILTERS_MENU).with(view),
                    MenuTrigger::Icon(IconId::MousePointer2),
                    vm.selection_title,
                    filters,
                    RectAlign::RIGHT_START,
                    out,
                );
            }
            visibility::show(ui, view, shows, out);
            if vm.debug {
                lighting::show(ui, view, area);
            }
        });
    });
}

/// The visual-style button (showing the style chosen) and its menu beside it.
fn style_menu(ui: &mut Ui, id: Id, vm: &ViewerToolbarVm, out: &mut Intents) {
    widgets::action_menu_button(
        ui,
        id,
        MenuTrigger::Icon(vm.style_icon),
        vm.style_title,
        &vm.style_menu,
        RectAlign::RIGHT_START,
        out,
    );
}
