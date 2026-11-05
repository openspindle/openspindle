//! Rows and items that are picked or clicked: a list row (a picker's option), an item's frame,
//! and a sidebar's menu button. One look for all of them: hovered muted, chosen half muted with a
//! ring, disabled faded by egui.

use egui::{Color32, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2};
use openspindle_present::IconId;

use super::lucide::paint_lucide;
use crate::theme::{self, icon, space, stroke};

/// How an item's frame looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ItemVariant {
    /// No border.
    #[default]
    Default,
    /// The theme's border.
    Outline,
    /// A tree's row: the sidebar accent while hovered or chosen, no border.
    Sidebar,
}

/// Paints an item's frame into `rect`: its variant's fill and border, muted while `hovered`, and
/// a primary ring while `chosen`.
pub fn paint_item(ui: &Ui, rect: Rect, variant: ItemVariant, hovered: bool, chosen: bool) {
    let t = theme::tokens(ui.ctx());
    if variant == ItemVariant::Sidebar {
        if hovered || chosen {
            ui.painter().rect_filled(rect, t.radius.md, t.sidebar_accent);
        }
        return;
    }
    let fill = match (chosen, hovered, variant) {
        (true, _, _) => t.row_selected(),
        (false, true, _) => t.row_hover(),
        (false, false, _) => Color32::TRANSPARENT,
    };
    let border = match (chosen, variant) {
        (true, _) => t.primary,
        (false, ItemVariant::Outline) => t.border,
        (false, _) => Color32::TRANSPARENT,
    };
    let width = match chosen {
        true => stroke::FOCUS,
        false => stroke::BORDER,
    };
    ui.painter().rect(rect, t.radius.md, fill, Stroke::new(width, border), StrokeKind::Inside);
}

/// A sidebar's menu button (icons `icon::LG`, hovered or active on the sidebar accent, the active
/// label medium) the width of `ui`.
pub fn sidebar_item(ui: &mut Ui, icon_id: IconId, label: &str, active: bool) -> Response {
    let t = theme::tokens(ui.ctx());
    let (rect, response) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), theme::ControlSize::Lg.height()),
        Sense::click(),
    );
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, active, label));
    let lit = active || response.hovered();
    let colour = match lit {
        true => t.sidebar_accent_foreground,
        false => t.sidebar_foreground,
    };
    if lit {
        ui.painter().rect_filled(rect, t.radius.md, t.sidebar_accent);
    }
    let icon_rect = Rect::from_min_size(
        egui::pos2(rect.left() + space::S2, rect.center().y - icon::LG / 2.0),
        Vec2::splat(icon::LG),
    );
    paint_lucide(ui.painter(), icon_rect, icon_id, colour);
    let font = match active {
        true => theme::medium(theme::size::XS),
        false => theme::regular(theme::size::XS),
    };
    let at = egui::pos2(icon_rect.right() + space::S2, rect.center().y);
    ui.painter().text(at, egui::Align2::LEFT_CENTER, label, font, colour);
    response
}
