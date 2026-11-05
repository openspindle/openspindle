//! Tabs, the line variant: a list `HEIGHT` high, its triggers medium at `size::XS` and dimmed at
//! rest, icons `icon::MD`, the active one in the foreground colour with a 2 px line under it.

use egui::{Id, Rect, RectAlign, Response, Role, Sense, Ui, UiBuilder, Vec2, WidgetInfo};
use openspindle_present::{IconId, TabVm};

use super::button::{ButtonSize, ButtonVariant};
use super::toggle_group::{Choice, ChoiceLook, choice_content, paint_choice, share};
use crate::Intents;
use crate::theme::{self, ControlSize, icon, space};

/// The list's height.
const HEIGHT: f32 = ControlSize::Lg.height();
/// The list's padding.
const INSET: f32 = 3.0;
/// A trigger's height: the list's inside its padding, less a pixel.
const TRIGGER: f32 = HEIGHT - 2.0 * INSET - 1.0;
/// How far below its trigger the active line ends; the line is `space::S0_5` thick.
const LINE_BELOW: f32 = 5.0;
/// How much of the foreground colour a trigger's text shows at rest in the light theme.
const REST: f32 = 0.6;

/// A row of tabs named `id`, `selected` active; returns the value of the tab clicked this frame. With
/// `fill`, the tabs share the row's width (a full-width list); otherwise each is as
/// wide as its content.
pub fn tabs<T: Copy + PartialEq>(
    ui: &mut Ui,
    id: Id,
    selected: T,
    items: &[Choice<'_, T>],
    fill: bool,
) -> Option<T> {
    let t = theme::tokens(ui.ctx());
    let font = theme::medium(theme::size::XS);
    let look = ChoiceLook { icon: icon::MD, stroke: icon::STROKE, gap: space::S1_5 };
    let mut chosen = None;
    let shared = share(ui.available_width() - 2.0 * INSET, items.len(), space::S1);
    let (row, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), HEIGHT), Sense::hover());
    let mut x = row.left() + INSET;
    for (index, item) in items.iter().enumerate() {
        let (content, galley) = choice_content(ui, item, font.clone(), look);
        let width = match fill {
            true => shared,
            false => content + 2.0 * space::S1_5,
        };
        let rect = Rect::from_min_size(egui::pos2(x, row.top() + INSET), Vec2::new(width, TRIGGER));
        x += width + space::S1;
        // A disabled tab fades as egui fades a disabled Ui.
        let mut tab = ui.new_child(UiBuilder::new().max_rect(rect));
        if !item.enabled {
            tab.disable();
        }
        let response: Response = tab.interact(rect, id.with(index), Sense::click());
        let active = item.value == selected;
        response.widget_info(|| WidgetInfo::selected(Role::Tab, item.enabled, active, item.label));
        let rest = match t.dark {
            true => t.muted_foreground,
            false => t.foreground.gamma_multiply(REST),
        };
        let colour = match active || (item.enabled && response.hovered()) {
            true => t.foreground,
            false => rest,
        };
        paint_choice(&tab, rect, item, galley, content, colour, look);
        if active {
            // The active line, `LINE_BELOW` under the trigger and `space::S0_5` thick.
            let line = Rect::from_min_max(
                egui::pos2(rect.left(), rect.bottom() + LINE_BELOW - space::S0_5),
                egui::pos2(rect.right(), rect.bottom() + LINE_BELOW),
            );
            tab.painter().rect_filled(line, 0.0, t.foreground);
        }
        if response.clicked() && !active {
            chosen = Some(item.value);
        }
        if let Some(tip) = item.tip {
            super::tooltip(response, tip, egui::RectAlign::TOP);
        }
    }
    chosen
}

/// A page tab's height (the header's), its padding at each side, its running dot (and the gap
/// after the label) and the active one's underline.
const PAGE_HEIGHT: f32 = ControlSize::Pad.height();
const PAGE_PADDING: f32 = space::S4;
const DOT: f32 = space::S2;
const DOT_GAP: f32 = space::S1_5;
const UNDERLINE: f32 = space::S0_5;
/// How much of the foreground colour an inactive page tab's label shows in the light theme.
const PAGE_REST: f32 = 0.6;
/// A document tab's close button, after the label, and the tab's padding after it.
const CLOSE: ButtonSize = ButtonSize::Xs;
const CLOSE_GAP: f32 = space::S1;
const CLOSE_PADDING: f32 = space::S2;

/// A page tab (`TabsLook::Page`): muted until active, the active
/// one underlined. The Job tab shows a red dot while a job runs, a tab with work under way a
/// spinner, a document's its close button. Clicking an available, inactive tab emits its commands.
pub fn page_tab(ui: &mut Ui, tab: &TabVm, out: &mut Intents) {
    let t = theme::tokens(ui.ctx());
    let rest = match t.dark {
        true => t.muted_foreground,
        false => t.foreground.gamma_multiply(PAGE_REST),
    };
    let colour = match tab.active {
        true => t.foreground,
        false => rest,
    };
    let galley =
        ui.painter().layout_no_wrap(tab.action.label().to_owned(), theme::medium(theme::size::XS), colour);
    // The Job tab keeps the room of its dot, so the tabs after it stay where they are when a job
    // starts.
    let dot = match (tab.running || tab.page == openspindle_app::Page::Job, &tab.busy) {
        (true, _) => DOT + DOT_GAP,
        (false, Some(_)) => icon::SM + DOT_GAP,
        (false, None) => 0.0,
    };
    let end = match tab.close {
        Some(_) => CLOSE_GAP + CLOSE.height() + CLOSE_PADDING,
        None => PAGE_PADDING,
    };
    let size = Vec2::new(PAGE_PADDING + galley.size().x + dot + end, PAGE_HEIGHT);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let response = ui.interact(rect, Id::unique(crate::ids::TAB).with(tab.page), Sense::click());
    let label = match tab.running {
        true => format!("{} (running)", tab.action.label()),
        false => tab.action.label().to_owned(),
    };
    response.widget_info(|| WidgetInfo::selected(Role::Tab, tab.action.enabled(), tab.active, &label));
    let colour = match response.hovered() {
        true => t.foreground,
        false => colour,
    };
    let text_at = egui::pos2(rect.left() + PAGE_PADDING, rect.center().y - galley.size().y / 2.0);
    ui.painter().galley(text_at, galley.clone(), colour);
    if tab.running {
        let centre = egui::pos2(text_at.x + galley.size().x + DOT_GAP + DOT / 2.0, rect.center().y);
        ui.painter().circle_filled(centre, DOT / 2.0, t.destructive);
    } else if tab.busy.is_some() {
        let centre = egui::pos2(text_at.x + galley.size().x + DOT_GAP + icon::SM / 2.0, rect.center().y);
        super::paint_spinner(ui, Rect::from_center_size(centre, Vec2::splat(icon::SM)), t.muted_foreground);
    }
    if tab.active {
        let line = Rect::from_min_max(
            egui::pos2(rect.left(), rect.bottom() - UNDERLINE),
            egui::pos2(rect.right(), rect.bottom()),
        );
        ui.painter().rect_filled(line, 0.0, t.foreground);
    }
    if response.clicked() && tab.action.enabled() && !tab.active {
        out.extend(tab.action.commands().cloned());
    }
    if let Some(close) = &tab.close {
        // Over the tab, so it takes its own clicks.
        let centre = egui::pos2(rect.right() - CLOSE_PADDING - CLOSE.height() / 2.0, rect.center().y);
        let at = Rect::from_center_size(centre, Vec2::splat(CLOSE.height()));
        let mut button = ui.new_child(UiBuilder::new().id_salt(tab.page).max_rect(at));
        super::action_icon_button(&mut button, IconId::X, close, ButtonVariant::Ghost, CLOSE, out);
    }
    if let Some(tip) = tab.action.reason().or(tab.busy.as_ref().map(|busy| busy.label.as_str())) {
        super::tooltip(response, tip, RectAlign::BOTTOM);
    }
}
