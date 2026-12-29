//! A row of a list (`ItemRowVm`): its check, media, title and description, its badges, its row
//! actions at its end while it is hovered, its right-click menu and the issues listed under it.
//! Every list of things (stock, materials, documents, devices, rules, checks) is made of these.

use egui::{Align, Layout, Rect, Response, Sense, Ui, UiBuilder, Vec2, WidgetInfo, pos2};
use openspindle_present::{ItemRowVm, MediaVm};

use super::item;
use super::list::{ItemVariant, paint_item};
use super::media::{MediaLook, paint_media};
use super::tool_card::TITLE_LINE;
use super::{
    ButtonSize, ButtonVariant, action_icon_button, badge_vm, context_menu, issue_line, menu_entries,
    numeric_text, paint_lucide, tooltip, truncated,
};
use crate::Intents;
use crate::theme::{self, icon, line, space, stroke};

/// A row's media box.
const MEDIA: f32 = icon::XXL;

/// `vm` across `ui`: a click emits its `open` action, faded while that is unavailable; its
/// actions show at its end while the pointer is over it, and with its menu are its right-click
/// menu. The response is the row's.
pub fn item_row(ui: &mut Ui, vm: &ItemRowVm, out: &mut Intents) -> Response {
    let t = theme::tokens(ui.ctx());
    let id = ui.make_persistent_id(("item-row", &vm.id));
    let (pad_x, size_pad_y) = item::PADDING;
    // A row without media or a description is one line high.
    let compact = vm.media.is_none() && vm.description.is_none();
    let pad_y = match compact {
        true => 0.0,
        false => size_pad_y,
    };
    let issues_id = id.with("issues");
    let issues = match vm.issues.is_empty() {
        true => 0.0,
        false => ui.data(|d| d.get_temp::<f32>(issues_id)).unwrap_or(0.0),
    };
    let text = match (vm.description.is_some(), compact) {
        (true, _) => TITLE_LINE + space::S1 + line::XS_RELAXED,
        (false, true) => line::ROW,
        (false, false) => TITLE_LINE,
    };
    let lead = match (&vm.media, &vm.check, &vm.mark) {
        (Some(_), _, _) => MEDIA,
        (None, Some(_), _) | (None, None, Some(_)) => icon::LG,
        (None, None, None) => 0.0,
    };
    let body = text.max(lead);
    let issues_room = match issues > 0.0 {
        true => space::S2 + issues,
        false => 0.0,
    };
    let height = 2.0 * (stroke::BORDER + pad_y) + body + issues_room;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::hover());
    let hovered = ui.rect_contains_pointer(rect);

    // A row whose action is unavailable fades as egui fades a disabled Ui.
    let mut row = ui.new_child(UiBuilder::new().max_rect(rect));
    let enabled = vm.open.as_ref().is_none_or(|open| open.enabled() || open.pending())
        && vm.choose.as_ref().is_none_or(|choose| choose.allowed);
    if !enabled {
        row.disable();
    }
    let clickable = vm.open.is_some() || vm.choose.is_some() || !vm.menu.is_empty();
    let sense = match clickable {
        true => Sense::click(),
        false => Sense::hover(),
    };
    let response = row.interact(rect, id, sense);
    response.widget_info(|| WidgetInfo::labeled(egui::Role::Button, enabled, &vm.title));
    let lit = (vm.open.is_some() || vm.choose.is_some()) && enabled && response.hovered();
    paint_item(&row, rect, ItemVariant::Default, lit, vm.selected);

    let inner = rect.shrink(stroke::BORDER).shrink2(Vec2::new(pad_x, pad_y));
    let centre = inner.top() + body / 2.0;
    let mut left = inner.left();
    if let Some(check) = &vm.check {
        let box_ = Rect::from_center_size(pos2(left + icon::LG / 2.0, centre), Vec2::splat(icon::LG));
        let toggle = row.interact(box_, id.with("check"), Sense::click());
        super::form::paint_checkbox(&row, box_, check.on.unwrap_or(false));
        if toggle.clicked() && check.action.enabled() {
            out.extend(check.action.commands().cloned());
        }
        left = box_.right() + item::GAP;
    }
    if let Some(mark) = &vm.mark {
        let box_ = Rect::from_center_size(pos2(left + icon::LG / 2.0, centre), Vec2::splat(icon::LG));
        let named = row.interact(box_, id.with("mark"), Sense::hover());
        paint_lucide(row.painter(), box_, mark.icon, t.foreground);
        tooltip(named, mark.tooltip, egui::RectAlign::TOP);
        left = box_.right() + item::GAP;
    }
    if let Some(media) = &vm.media {
        let box_ = Rect::from_center_size(pos2(left + MEDIA / 2.0, centre), Vec2::splat(MEDIA));
        paint_media(row.painter(), box_, media, row_look(&row, media));
        left = box_.right() + item::GAP;
    }

    // The actions, from the row's end, while it is hovered; their room is kept meanwhile.
    let buttons = vm.actions.iter().filter(|action| action.icon().is_some()).count();
    let reserved = match buttons {
        0 => 0.0,
        n => n as f32 * ButtonSize::Sm.height() + (n - 1) as f32 * space::S1 + item::GAP,
    };
    let line_rect =
        Rect::from_min_max(pos2(inner.left(), inner.top()), pos2(inner.right(), inner.top() + body));
    if hovered && buttons > 0 {
        let mut actions =
            row.new_child(UiBuilder::new().max_rect(line_rect).layout(Layout::right_to_left(Align::Center)));
        actions.spacing_mut().item_spacing.x = space::S1;
        for action in &vm.actions {
            if let Some(icon) = action.icon() {
                action_icon_button(&mut actions, icon, action, ButtonVariant::Ghost, ButtonSize::Sm, out);
            }
        }
    }

    // The title with its badges after it, and the description under it, centred on the media.
    let right = line_rect.right() - reserved;
    let top = centre - text / 2.0;
    let title_line = match compact {
        true => line::ROW,
        false => TITLE_LINE,
    };
    let badges = badges_width(&mut row, vm, left, right, top);
    let title_width = (right - left - badges).max(0.0);
    let title = truncated(&row, &vm.title, theme::medium(theme::size::XS), t.foreground, title_width);
    let shown = title.size().x;
    let title_at = pos2(left, top + (title_line - title.size().y) / 2.0);
    row.painter().galley(title_at, title, t.foreground);
    if !vm.badges.is_empty() {
        let strip = Rect::from_min_max(pos2(left + shown + space::S2, top), pos2(right, top + title_line));
        let mut badge_ui =
            row.new_child(UiBuilder::new().max_rect(strip).layout(Layout::left_to_right(Align::Center)));
        badge_ui.spacing_mut().item_spacing.x = space::S1;
        for badge in &vm.badges {
            badge_vm(&mut badge_ui, badge);
        }
    }
    if let Some(description) = &vm.description {
        let mut job = numeric_text(description, theme::size::XS, t.muted_foreground);
        job.wrap = egui::text::TextWrapping::truncate_at_width((right - left).max(0.0));
        let galley = row.painter().layout_job(job);
        let at = pos2(left, top + TITLE_LINE + space::S1 + (line::XS_RELAXED - galley.size().y) / 2.0);
        row.painter().galley(at, galley, t.muted_foreground);
    }

    // The issues, one to a line under the row's contents, indented to its title.
    if !vm.issues.is_empty() {
        let below = Rect::from_min_max(pos2(left, inner.top() + body + space::S2), inner.max);
        let mut list = row.new_child(UiBuilder::new().max_rect(below).layout(Layout::top_down(Align::Min)));
        list.spacing_mut().item_spacing.y = space::S1;
        for issue in &vm.issues {
            issue_line(&mut list, issue, out);
        }
        let measured = list.min_rect().height();
        if (measured - issues).abs() > 0.5 {
            ui.data_mut(|d| d.insert_temp(issues_id, measured));
            ui.ctx().request_discard("item row issues measured");
            ui.ctx().request_repaint();
        }
    }

    finish(&response, vm, out);
    response
}

/// The look of a row's media: on the row's own ground, a tool whole.
fn row_look(ui: &Ui, media: &MediaVm) -> MediaLook {
    let t = theme::tokens(ui.ctx());
    let look = MediaLook::new(ui.ctx(), t.background);
    match media {
        MediaVm::Tool(_) => look.with_tool(super::ToolFrame::Cutting),
        _ => look,
    }
}

/// The width the badges take after the title, with the space before them; 0 without any. They
/// are laid out out of sight to be measured.
fn badges_width(ui: &mut Ui, vm: &ItemRowVm, left: f32, right: f32, top: f32) -> f32 {
    if vm.badges.is_empty() {
        return 0.0;
    }
    let strip = Rect::from_min_max(pos2(left, top), pos2(right.max(left), top + TITLE_LINE));
    let mut probe = ui
        .new_child(UiBuilder::new().max_rect(strip).layout(Layout::left_to_right(Align::Center)).invisible());
    probe.spacing_mut().item_spacing.x = space::S1;
    for badge in &vm.badges {
        badge_vm(&mut probe, badge);
    }
    probe.min_rect().width() + space::S2
}

/// What the row's click does, its tooltip and its right-click menu.
fn finish(response: &Response, vm: &ItemRowVm, out: &mut Intents) {
    if let Some(open) = &vm.open {
        if response.clicked() && open.enabled() {
            out.extend(open.commands().cloned());
        }
        if let Some(tip) = open.tip() {
            tooltip(response.clone(), tip, egui::RectAlign::TOP);
        }
    }
    if let Some(reason) = vm.choose.as_ref().and_then(openspindle_present::reason_of) {
        tooltip(response.clone(), reason, egui::RectAlign::BOTTOM);
    }
    if !vm.menu.is_empty() {
        context_menu(response, |ui| menu_entries(ui, &vm.menu, out));
    }
}
