//! Dropdown and context menus (at least `MIN_WIDTH` wide, on the popover fill with a shadow and a
//! faint ring) and their rows: items (highlighted with a faint foreground wash), checkbox items
//! (a check at the end), separators and submenus (a chevron at the end) and group labels. A select's
//! popup is made of the same rows.
//!
//! A row's click closes the whole menu, except a checkbox item's, which leaves it open.

use egui::containers::menu::SubMenu;
use egui::{
    Color32, Popup, PopupCloseBehavior, Rect, RectAlign, Response, Role, Sense, Ui, Vec2, WidgetInfo,
};
use openspindle_present::{Availability, IconId, MenuEntryVm, reason_of};

use super::lucide::paint_lucide;
use crate::Intents;
use crate::theme::{self, CONTROL_HEIGHT, icon, space, width};

/// Where a menu keeps its widest row's width; salted with the menu's id.
const WIDEST: &str = "widgets.menu.widest";

/// A menu's least width.
const MIN_WIDTH: f32 = width::MENU_MIN;
/// The gap between a menu and its trigger.
pub(super) const GAP: f32 = space::S1;
/// A checkbox item's room for its check.
const CHECK_ROOM: f32 = space::S8;

/// A menu at `align` of `trigger`, `gap` from it and `width` wide (a header menu's, a
/// side menu beside a toolbar); a click on `trigger` opens and closes it. Its rows are the menu's
/// rows, back to back.
pub fn menu_at<R>(
    trigger: &Response,
    align: RectAlign,
    gap: f32,
    width: f32,
    add_rows: impl FnOnce(&mut Ui) -> R,
) -> Option<R> {
    Popup::menu(trigger)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .align(align)
        .gap(gap)
        .width(width)
        .show(|ui| rows(ui, width, add_rows))
        .map(|inner| inner.inner)
}

/// A menu at the pointer when `response` is secondary-clicked.
pub fn context_menu<R>(response: &Response, add_rows: impl FnOnce(&mut Ui) -> R) -> Option<R> {
    Popup::context_menu(response)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .width(MIN_WIDTH)
        .show(|ui| rows(ui, MIN_WIDTH, add_rows))
        .map(|inner| inner.inner)
}

/// The rows, at least `width` wide with the frame's padding, and as wide as the widest row
/// (measured the frame before; a menu's first frame is a hidden sizing pass).
pub(super) fn rows<R>(ui: &mut Ui, width: f32, add_rows: impl FnOnce(&mut Ui) -> R) -> R {
    let inner = width - 2.0 * f32::from(ui.style().spacing.menu_margin.left);
    let key = ui.scope_id().with(WIDEST);
    let widest = ui.data(|d| d.get_temp::<f32>(key)).unwrap_or(0.0);
    ui.set_min_width(inner);
    ui.set_max_width(inner.max(widest));
    ui.spacing_mut().item_spacing.y = 0.0;
    let inner = add_rows(ui);
    let used = ui.min_rect().width();
    ui.data_mut(|d| d.insert_temp(key, used));
    inner
}

/// What a row draws at its end.
enum End<'a> {
    None,
    Shortcut(&'a str),
    /// A check when true, and a shortcut before it.
    Check(bool, Option<&'a str>),
    Chevron,
}

/// A row: `icon`, `label`, and its end; highlighted while hovered or `open`.
fn row(ui: &mut Ui, icon: Option<IconId>, label: &str, end: End<'_>, open: bool, role: Role) -> Response {
    row_in(ui, Lead::of(icon), label, false, end, open, role)
}

/// What leads a row: nothing, an icon, or what a painter draws in an icon's square (a swatch).
#[derive(Clone, Copy)]
enum Lead<'a> {
    None,
    Icon(IconId),
    Paint(&'a dyn Fn(&egui::Painter, Rect)),
}

impl Lead<'_> {
    fn of(icon: Option<IconId>) -> Self {
        icon.map_or(Self::None, Self::Icon)
    }
}

/// [`row`] whose label's digits are in the numeric face when `numeric`.
fn row_in(
    ui: &mut Ui,
    lead_with: Lead<'_>,
    label: &str,
    numeric: bool,
    end: End<'_>,
    open: bool,
    role: Role,
) -> Response {
    let t = theme::tokens(ui.ctx());
    let galley = super::text::control_label(ui, label, numeric, Color32::PLACEHOLDER, None);
    let shortcut = match end {
        End::Shortcut(text) | End::Check(_, Some(text)) => Some(ui.painter().layout_no_wrap(
            text.to_owned(),
            theme::regular(theme::size::XXS),
            t.muted_foreground,
        )),
        End::None | End::Check(_, None) | End::Chevron => None,
    };
    let pad = space::S2;
    let lead = match lead_with {
        Lead::Icon(_) | Lead::Paint(_) => icon::MD + pad,
        Lead::None => 0.0,
    };
    // `CHECK_ROOM` for a checkbox item, and its shortcut; the end's width and `space::S2` for the rest.
    let trail = match (&end, &shortcut) {
        (End::Check(..), Some(s)) => CHECK_ROOM + s.size().x + pad,
        (End::Check(..), None) => CHECK_ROOM,
        (End::Chevron, _) => pad + icon::MD + pad,
        (_, Some(s)) => pad + s.size().x + pad,
        (End::None | End::Shortcut(_), None) => pad,
    };
    let width = ui.available_width().max(pad + lead + galley.size().x + trail);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, CONTROL_HEIGHT), Sense::click());
    let enabled = ui.is_enabled();
    let checked = matches!(end, End::Check(true, _));
    response.widget_info(|| WidgetInfo::selected(role, enabled, checked, label));
    let highlighted = enabled && (open || response.hovered() || response.has_focus());
    if highlighted {
        ui.painter().rect_filled(rect, t.radius.md, t.menu_highlight());
    }
    // A disabled Ui is faded by egui (`disabled_alpha`).
    let colour = match highlighted {
        true => t.accent_foreground,
        false => t.popover_foreground,
    };
    let mut x = rect.left() + pad;
    let at = Rect::from_center_size(egui::pos2(x + icon::MD / 2.0, rect.center().y), Vec2::splat(icon::MD));
    match lead_with {
        Lead::Icon(icon_id) => paint_lucide(ui.painter(), at, icon_id, colour),
        Lead::Paint(paint) => paint(ui.painter(), at),
        Lead::None => {}
    }
    x += lead;
    ui.painter().galley(egui::pos2(x, rect.center().y - galley.size().y / 2.0), galley, colour);
    let end_icon = |icon_id: IconId| {
        let at = Rect::from_center_size(
            egui::pos2(rect.right() - pad - icon::MD / 2.0, rect.center().y),
            Vec2::splat(icon::MD),
        );
        paint_lucide(ui.painter(), at, icon_id, colour);
    };
    match end {
        End::Check(true, _) => end_icon(IconId::Check),
        End::Chevron => end_icon(IconId::ChevronRight),
        End::Check(false, _) | End::None | End::Shortcut(_) => {}
    }
    if let Some(s) = shortcut {
        let muted = match highlighted {
            true => t.accent_foreground,
            false => t.muted_foreground,
        };
        // A checkbox item's shortcut stands clear of its check.
        let end = match end {
            End::Check(..) => rect.right() - CHECK_ROOM,
            End::None | End::Shortcut(_) | End::Chevron => rect.right() - pad,
        };
        let at = egui::pos2(end - s.size().x, rect.center().y - s.size().y / 2.0);
        ui.painter().galley(at, s, muted);
    }
    response
}

/// An item with an optional icon and `shortcut`; a
/// click closes the menu.
pub fn menu_entry(ui: &mut Ui, icon: Option<IconId>, label: &str, shortcut: Option<&str>) -> Response {
    let end = match shortcut {
        Some(s) => End::Shortcut(s),
        None => End::None,
    };
    let response = row(ui, icon, label, end, false, Role::MenuItem);
    if response.clicked() {
        ui.close();
    }
    response
}

/// An item that is one of a choice (a select's option, a menu's current mode): an optional icon,
/// its label, `shortcut`, and a check at its end when `checked`; a click closes the menu.
pub fn menu_choice(
    ui: &mut Ui,
    icon: Option<IconId>,
    label: &str,
    checked: bool,
    shortcut: Option<&str>,
) -> Response {
    menu_choice_in(ui, icon, label, false, checked, shortcut)
}

/// [`menu_choice`] whose label's digits are in the numeric face when `numeric` (an option of a
/// select of values, `OptionSelect numeric`).
pub fn menu_choice_in(
    ui: &mut Ui,
    icon: Option<IconId>,
    label: &str,
    numeric: bool,
    checked: bool,
    shortcut: Option<&str>,
) -> Response {
    let response =
        row_in(ui, Lead::of(icon), label, numeric, End::Check(checked, shortcut), false, Role::MenuItemRadio);
    if response.clicked() {
        ui.close();
    }
    response
}

/// [`menu_choice`] led by what `paint` draws in an icon's square (a material's swatch).
pub fn menu_choice_painted(
    ui: &mut Ui,
    paint: &dyn Fn(&egui::Painter, Rect),
    label: &str,
    checked: bool,
) -> Response {
    let response =
        row_in(ui, Lead::Paint(paint), label, false, End::Check(checked, None), false, Role::MenuItemRadio);
    if response.clicked() {
        ui.close();
    }
    response
}

/// A menu's group label (muted, at `size::XS`).
pub fn menu_label(ui: &mut Ui, text: &str) -> Response {
    let t = theme::tokens(ui.ctx());
    egui::Frame::new()
        .inner_margin(theme::pad_xy(space::S2, space::S1_5))
        .show(ui, |ui| {
            ui.label(
                egui::RichText::new(text).font(theme::regular(theme::size::XS)).color(t.muted_foreground),
            )
        })
        .inner
}

/// A checkbox or radio item with its `shortcut` before the check. A click
/// keeps the menu open.
pub fn menu_check_entry(ui: &mut Ui, label: &str, checked: bool, shortcut: Option<&str>) -> Response {
    row(ui, None, label, End::Check(checked, shortcut), false, Role::MenuItemCheckBox)
}

/// A separator, across the menu's padding.
pub fn menu_separator(ui: &mut Ui) {
    let t = theme::tokens(ui.ctx());
    let margin = f32::from(ui.style().spacing.menu_margin.left);
    // `space::S1` around the 1 px line.
    let (rect, _) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 2.0 * space::S1 + 1.0), Sense::hover());
    let line = Rect::from_min_max(
        egui::pos2(rect.left() - margin, rect.center().y - 0.5),
        egui::pos2(rect.right() + margin, rect.center().y + 0.5),
    );
    ui.painter().rect_filled(line, 0.0, t.foreground.gamma_multiply(0.05));
}

/// [`menu_submenu`] while `availability` allows; refused, its row is disabled with the reason as
/// its tooltip.
pub fn menu_submenu_gated<R>(
    ui: &mut Ui,
    icon: Option<IconId>,
    label: &str,
    availability: &Availability,
    add_rows: impl FnOnce(&mut Ui) -> R,
) -> Option<R> {
    let reason = reason_of(availability);
    ui.add_enabled_ui(availability.allowed, |ui| submenu(ui, icon, label, reason, add_rows)).inner
}

/// A submenu's trigger row, `reason` its tooltip, and its rows while it is open.
fn submenu<R>(
    ui: &mut Ui,
    icon: Option<IconId>,
    label: &str,
    reason: Option<&str>,
    add_rows: impl FnOnce(&mut Ui) -> R,
) -> Option<R> {
    let id = ui.next_auto_id();
    let open = ui.ctx().read_response(SubMenu::id_from_widget_id(id)).is_some();
    let mut response = row(ui, icon, label, End::Chevron, open, Role::MenuItem);
    if let Some(reason) = reason {
        response = super::tooltip(response, reason, RectAlign::RIGHT);
    }
    SubMenu::new().show(ui, &response, |ui| rows(ui, MIN_WIDTH, add_rows)).map(|inner| inner.inner)
}

/// Makes a menu's rows `width` wide in all, its padding included.
pub fn menu_width(ui: &mut Ui, width: f32) {
    ui.set_min_width(width - 2.0 * f32::from(ui.style().spacing.menu_margin.left));
}

/// What a menu's entries did besides emitting commands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MenuOutcome {
    #[default]
    None,
    /// Its Rename entry was clicked: the row it belongs to opens its name for editing.
    Rename,
}

impl MenuOutcome {
    /// `self`, or `other` while `self` is nothing.
    fn or(self, other: Self) -> Self {
        match self {
            Self::None => other,
            Self::Rename => self,
        }
    }
}

/// `entries` as a menu's rows, in a menu opened by [`dropdown_menu`], [`menu_at`] or
/// [`context_menu`]: an action (with its shortcut), a setting checked while it is on, a choice
/// checked while it is the one chosen, a submenu (disabled with its reason while none of its
/// entries can be used), a heading, a separator, or Rename. A click on an action, a toggle or a
/// choice emits its commands; a click on Rename returns [`MenuOutcome::Rename`].
pub fn menu_entries(ui: &mut Ui, entries: &[MenuEntryVm], out: &mut Intents) -> MenuOutcome {
    let mut outcome = MenuOutcome::None;
    for entry in entries {
        let each = match entry {
            MenuEntryVm::Action { action, shortcut } => {
                super::action_menu_item(ui, None, action, None, shortcut.as_deref(), out);
                MenuOutcome::None
            }
            MenuEntryVm::Toggle { toggle, shortcut } => {
                super::toggle_menu_item(ui, toggle, shortcut.as_deref(), out);
                MenuOutcome::None
            }
            MenuEntryVm::Choice { choice, shortcut } => {
                let check = Some(choice.selected);
                super::action_menu_item(ui, None, &choice.action, check, shortcut.as_deref(), out);
                MenuOutcome::None
            }
            MenuEntryVm::Submenu { label, icon, availability, entries } => {
                menu_submenu_gated(ui, *icon, label, availability, |ui| menu_entries(ui, entries, out))
                    .unwrap_or_default()
            }
            MenuEntryVm::Label(text) => {
                menu_label(ui, text);
                MenuOutcome::None
            }
            MenuEntryVm::Separator => {
                menu_separator(ui);
                MenuOutcome::None
            }
            MenuEntryVm::Rename(label) => match menu_entry(ui, None, label, None).clicked() {
                true => MenuOutcome::Rename,
                false => MenuOutcome::None,
            },
        };
        outcome = outcome.or(each);
    }
    outcome
}
