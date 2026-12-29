//! A tree (`TreeVm`): its search over its rows, the rows in a scrolling list, and "No matches"
//! while the search shows none. Every tree is drawn by this one widget: the setup tree and a
//! model's document's tree.
//!
//! A row is a group or an item (`TreeNodeVm`): its chevron while it holds rows, its eye, its icon
//! and name (renamed in place), its value (a position's X, Y and Z, an operation's tool in the
//! tree's tool column), its count, its loading indicator, and its actions at its end while it is
//! hovered or selected, where they take the value's place; its right-click menu repeats them by
//! their verbs. A row looks the same whatever its state: a muted one is only faint.
//!
//! Which rows are open is UI memory, by row id; a search opens every match, and what is toggled
//! during it is forgotten when the search changes. A row selected outside the tree (the 3D view)
//! opens the rows it lies under and scrolls into view.

use std::cell::Cell;
use std::sync::Arc;

use egui::{
    Align, Color32, FontId, Galley, Id, Layout, Rect, RectAlign, Response, Sense, Ui, UiBuilder, Vec2,
};
use openspindle_ports::Finish;
use openspindle_present::{
    ActionVm, BadgeVm, EyeVm, IconId, RevealVm, SelectVm, TreeActionVm, TreeGroupVm, TreeItemVm, TreeNodeVm,
    TreeToolVm, TreeValueVm, TreeVm, chevron_label,
};

use super::form::{TextLook, commit_text_with};
use super::list::{ItemVariant, paint_item};
use super::media::{MediaLook, paint_tool_media};
use super::menu::{MenuOutcome, context_menu, menu_entries};
use super::tool_picture::ToolFrame;
use super::{ButtonSize, ButtonVariant};
use crate::theme::{CONTROL_HEIGHT, ControlSize, icon, opacity, space};
use crate::{Intents, ids, theme};

// ---------------------------------------------------------------------------------------------
// Metrics

/// A row's height, its highlight's: rows stand back to back.
const ROW: f32 = CONTROL_HEIGHT;
/// The indent per level.
const INDENT: f32 = space::S3;
/// The rows' list inset at its sides and under the last row.
const LIST_INSET: f32 = space::S2;
const LIST_BOTTOM: f32 = space::S3;
/// A row's inset at its ends: its highlight's, and where its content starts.
const ROW_INSET: f32 = space::S1;
/// The gap between a row's parts.
const GAP: f32 = space::S1;
/// A row's icon button.
const ICON: f32 = ControlSize::Sm.height();
/// The chevron's place, as wide as its glyph and a little room, and as tall as an icon button:
/// the place a row without one leaves too.
const CHEVRON: Vec2 = Vec2::new(icon::SM + space::S1, ICON);
/// The search's inset: in line with the rows' content (the list's and a row's inset), and as far
/// over the first row's highlight.
const SEARCH_INSET: f32 = LIST_INSET + ROW_INSET;
/// The row's main button: its padding at its end (its icon follows the chevron), the gap
/// between its parts and its icon.
const BUTTON_PAD: f32 = space::S1;
const BUTTON_GAP: f32 = space::S2;
const BUTTON_ICON: f32 = icon::LG;
/// The room a row's name keeps before the tool column is left out.
const LABEL_MIN: f32 = 96.0;
/// The tool column's share of what a row's name and it have, and the widths it keeps within.
const TOOL_SHARE: f32 = 0.5;
const TOOL_MIN: f32 = 96.0;
const TOOL_MAX: f32 = 180.0;
/// A tool's picture in its column (the row's height but its insets, so its shoulder and shank
/// show), and where its text starts after it.
const TOOL_PICTURE: Vec2 = Vec2::new(icon::XS, ROW - 2.0 * ROW_INSET);
const TOOL_TEXT_AT: f32 = TOOL_PICTURE.x + space::S2;
/// The icon an action shows when it has none of its own.
const ACTION_ICON: IconId = IconId::Box;

/// `vm` named `id`: its search, then its rows, which scroll within `max_height`. The search, the
/// rows and what follows them stack without gaps.
pub fn tree(ui: &mut Ui, id: Id, vm: &TreeVm, max_height: f32, out: &mut Intents) {
    let tree = Tree::new(ui, id, vm);
    super::stack(ui, |ui| {
        let margin = theme::pad(SEARCH_INSET);
        if let Some(search) = &vm.search {
            egui::Frame::new().inner_margin(margin).show(ui, |ui| {
                super::search_text(ui, id.with("search"), search, out);
            });
        }
        let list = theme::pad_edges(LIST_INSET, LIST_INSET, 0.0, LIST_BOTTOM);
        egui::Frame::new().inner_margin(list).show(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt(id.with("scroll"))
                .max_height(max_height)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    for node in &vm.nodes {
                        node_rows(ui, &tree, node, 0, out);
                    }
                    if let Some(empty) = &vm.empty {
                        egui::Frame::new()
                            .inner_margin(theme::pad_xy(SEARCH_INSET - LIST_INSET, 0.0))
                            .show(ui, |ui| super::empty_vm(ui, empty, out));
                    }
                });
        });
    });
    tree.finish(ui);
}

// ---------------------------------------------------------------------------------------------
// The tree's memory

/// What a frame of a tree needs besides the view model: whether it searches, where its open rows
/// are kept, the row to scroll to, and how its tool column lays out.
struct Tree {
    /// Where the tree keeps what it remembers: its open rows, the row it last revealed, the row
    /// to scroll to, how its tool column lays out.
    base: Id,
    searching: bool,
    /// Where the open state is kept: the user's choices, or this search's.
    open_key: Id,
    /// The tool column's width this frame, 0 while it is left out: as the tool rows' room and
    /// widest tool were at the last.
    tool: f32,
    /// What the tool rows drawn this frame have: the least room for a name and the column, and
    /// the widest tool.
    tool_rows: Cell<(f32, f32)>,
    /// A row to scroll into view this frame.
    scroll_to: Option<String>,
}

impl Tree {
    /// The tree remembered under `base` for `vm`: a search opens every match, and what is
    /// toggled during it is forgotten when the search changes. A row newly selected (`reveal`)
    /// opens the rows it lies under, and scrolls into view.
    fn new(ui: &Ui, base: Id, vm: &TreeVm) -> Self {
        let search = vm.search.as_ref().map_or("", |search| search.value.trim());
        let searching = !search.is_empty();
        let open_key = match searching {
            true => base.with("search").with(search),
            false => base.with("open"),
        };
        reveal(ui, base, vm.reveal.as_ref());
        let scroll_to = ui.data(|d| d.get_temp::<String>(base.with("scroll")));
        let tool = ui.data(|d| d.get_temp::<f32>(base.with("tool"))).unwrap_or(0.0);
        Self { base, searching, open_key, tool, tool_rows: Cell::new((f32::INFINITY, 0.0)), scroll_to }
    }

    fn open(&self, ui: &Ui, row: &str, default: bool) -> bool {
        let default = default || self.searching;
        ui.data(|d| d.get_temp::<bool>(self.open_key.with(row))).unwrap_or(default)
    }

    fn set_open(&self, ui: &Ui, row: &str, open: bool) {
        ui.data_mut(|d| d.insert_temp(self.open_key.with(row), open));
    }

    /// Notes a tool row's `room` for its name and the column, and its tool's `width`.
    fn tool_row(&self, room: f32, width: f32) {
        let (least, widest) = self.tool_rows.get();
        self.tool_rows.set((least.min(room), widest.max(width)));
    }

    /// Ends the frame: a row asked for that was not drawn (filtered out by the search) has
    /// nothing to scroll to; the tool column lays out next frame as this frame's rows have
    /// room for.
    fn finish(&self, ui: &Ui) {
        if self.scroll_to.is_some() {
            ui.data_mut(|d| d.remove::<String>(self.base.with("scroll")));
        }
        let (room, widest) = self.tool_rows.get();
        let column = (room * TOOL_SHARE).min(TOOL_MAX).min(widest);
        let tool = match column >= TOOL_MIN && room - column >= LABEL_MIN {
            true => column,
            false => 0.0,
        };
        if (tool - self.tool).abs() > 0.5 {
            ui.data_mut(|d| d.insert_temp(self.base.with("tool"), tool));
            ui.ctx().request_repaint();
        }
    }

    /// Scrolls `response` into view when it is the row asked for.
    fn scroll_if_asked(&self, ui: &Ui, row: &str, response: &Response) {
        if self.scroll_to.as_deref() == Some(row) {
            response.scroll_to_me(None);
            ui.data_mut(|d| d.remove::<String>(self.base.with("scroll")));
        }
    }
}

/// Opens the way to a newly selected row (in the tree or the 3D view) and asks for it to scroll
/// into view. What was selected when the tree first showed stays where it is.
fn reveal(ui: &Ui, base: Id, reveal: Option<&RevealVm>) {
    let seen = base.with("revealed");
    let last = ui.data(|d| d.get_temp::<Option<RevealVm>>(seen));
    if last.as_ref() == Some(&reveal.cloned()) {
        return;
    }
    ui.data_mut(|d| d.insert_temp(seen, reveal.cloned()));
    let (Some(_), Some(reveal)) = (last, reveal) else {
        return;
    };
    // The choices outside a search: the way stays open after it.
    let open = base.with("open");
    ui.data_mut(|d| {
        for row in &reveal.ancestors {
            d.insert_temp(open.with(row.as_str()), true);
        }
        d.insert_temp(base.with("scroll"), reveal.row.as_str().to_owned());
    });
}

// ---------------------------------------------------------------------------------------------
// Rows

/// A node at `depth` and the nodes under it, while it is open.
fn node_rows(ui: &mut Ui, tree: &Tree, node: &TreeNodeVm, depth: usize, out: &mut Intents) {
    if !node.shown() {
        return;
    }
    let open = match node {
        TreeNodeVm::Group(group) => group_row(ui, tree, group, depth, out),
        TreeNodeVm::Item(item) => item_row(ui, tree, item, depth, out),
    };
    if open {
        for child in node.children() {
            node_rows(ui, tree, child, depth + 1, out);
        }
    }
}

/// A group's row: its chevron, eye, icon and name, its loading indicator and count, and its
/// actions while it is hovered or selected. Returns whether it is open.
fn group_row(ui: &mut Ui, tree: &Tree, vm: &TreeGroupVm, depth: usize, out: &mut Intents) -> bool {
    let open = tree.open(ui, vm.row.as_str(), vm.open);
    let hovered = vm.selected || next_row_hovered(ui);
    let actions = shown_actions(&vm.actions, hovered);
    let response = row(ui, vm.row.as_str(), depth, vm.selected, true, |ui| {
        chevron(ui, tree, vm.row.as_str(), &vm.label, open);
        if let Some(eye_vm) = &vm.eye {
            eye(ui, eye_vm, out);
        }
        let spinner = vm.loading.as_ref().map_or(0.0, |_| ICON + GAP);
        let trailing = spinner + trailing_width(ui, actions.len(), vm.count.as_ref());
        let parts =
            ButtonParts { icon: vm.icon, swatch: None, label: &vm.label, value: None, title: &vm.title };
        let button = button(ui, vm.row.as_str(), &parts, (vm.selected, false), trailing);
        if let Some(loading) = &vm.loading {
            row_spinner(ui, &loading.label);
        }
        if let Some(count) = &vm.count {
            super::badge_vm(ui, count);
        }
        row_actions(ui, &actions, None, out);
        Some(button)
    });
    if response.clicked() {
        click(ui, tree, vm.row.as_str(), vm.select.as_ref(), open, out);
    }
    if !vm.menu.is_empty() {
        context_menu(&response, |ui| menu_entries(ui, &vm.menu, out));
    }
    tree.scroll_if_asked(ui, vm.row.as_str(), &response);
    open
}

/// An item's row: its chevron when it holds rows, its eye, its icon and name (a field while it is
/// renamed), its value, its error count and its actions; the value gives its place to the
/// actions while the row is hovered or selected. Returns whether it is open.
fn item_row(ui: &mut Ui, tree: &Tree, vm: &TreeItemVm, depth: usize, out: &mut Intents) -> bool {
    let expandable = vm.children.iter().any(TreeNodeVm::shown);
    let open = expandable && tree.open(ui, vm.row.as_str(), vm.open);
    let rename_id = Id::unique(ids::RENAME).with(vm.row.as_str());
    let editing = vm.rename.is_some() && renaming(ui, rename_id);
    let hovered = vm.selected || editing || next_row_hovered(ui);
    let actions = shown_actions(&vm.actions, hovered);
    let active = vm.select.is_some() || expandable || !vm.menu.is_empty() || vm.rename.is_some();
    let response = row(ui, vm.row.as_str(), depth, vm.selected, active, |ui| {
        match expandable {
            true => chevron(ui, tree, vm.row.as_str(), &vm.label, open),
            false => chevron_spacer(ui),
        }
        if let Some(eye_vm) = &vm.eye {
            eye(ui, eye_vm, out);
        }
        let badges = trailing_width(ui, 0, vm.badge.as_ref());
        let (slot, tool) = match &vm.value {
            Some(TreeValueVm::Tool(tool)) => {
                tree.tool_row(ui.available_width() - badges, tool_width(ui, tool));
                (tool_slot(tree, &actions, hovered), (!hovered && tree.tool > 0.0).then_some(tool))
            }
            _ => (actions_width(actions.len()), None),
        };
        let trailing = badges + slot;
        let button = match (&vm.rename, editing) {
            (Some(rename), true) => {
                ui.scope(|ui| {
                    ui.set_width((ui.available_width() - trailing).max(ICON));
                    let field = commit_text_with(ui, rename_id.with("field"), rename, inline(), out);
                    if field.lost_focus() {
                        ui.data_mut(|d| d.remove::<bool>(rename_id));
                    }
                });
                None
            }
            _ => {
                let value = match &vm.value {
                    Some(TreeValueVm::Axes(_)) if !hovered || actions.is_empty() => vm.value.as_ref(),
                    _ => None,
                };
                let parts = ButtonParts {
                    icon: vm.icon,
                    swatch: vm.swatch.as_ref(),
                    label: &vm.label,
                    value,
                    title: &vm.title,
                };
                Some(button(ui, vm.row.as_str(), &parts, (vm.selected, vm.muted), trailing))
            }
        };
        if let Some(badge) = &vm.badge {
            super::badge_vm(ui, badge);
        }
        let rename = vm.rename.as_ref().filter(|_| !editing).map(|_| rename_id);
        match tool {
            Some(tool) => tool_cell(ui, tool, slot, tree.tool, vm.muted),
            None => {
                ui.allocate_ui_with_layout(
                    Vec2::new(slot, ROW),
                    Layout::right_to_left(Align::Center),
                    |ui| {
                        ui.spacing_mut().item_spacing.x = GAP;
                        row_actions(ui, &actions, rename, out);
                    },
                );
            }
        }
        button
    });
    let rename = vm.rename.as_ref().filter(|_| !editing);
    match rename {
        Some(_) if response.double_clicked() => start_rename(ui, rename_id),
        _ if !editing && response.clicked() => {
            click(ui, tree, vm.row.as_str(), vm.select.as_ref(), open, out)
        }
        _ => {}
    }
    if !vm.menu.is_empty() {
        let outcome = context_menu(&response, |ui| menu_entries(ui, &vm.menu, out));
        if let (Some(MenuOutcome::Rename), Some(_)) = (outcome, rename) {
            start_rename(ui, rename_id);
        }
    }
    tree.scroll_if_asked(ui, vm.row.as_str(), &response);
    open
}

/// A row's click: what it selects (with ⌘ or Shift held, what those select), or it opens or
/// closes when it selects nothing.
fn click(ui: &Ui, tree: &Tree, row: &str, select: Option<&SelectVm>, open: bool, out: &mut Intents) {
    match select {
        Some(select) => {
            let modifiers = ui.input(|i| i.modifiers);
            out.extend(select.commands(modifiers.command, modifiers.shift).iter().cloned());
        }
        None => tree.set_open(ui, row, !open),
    }
}

/// The actions a row shows: all while it is hovered or selected, else only a lock that is on.
fn shown_actions(actions: &[TreeActionVm], hovered: bool) -> Vec<&TreeActionVm> {
    actions
        .iter()
        .filter(|each| hovered || matches!(each, TreeActionVm::Toggle(toggle) if toggle.on == Some(true)))
        .collect()
}

/// `actions` from the right end of `ui`, last first; the pencil opens `rename` (its id and the
/// name), and stands empty while the name is being edited (it would only throw away what was
/// typed).
fn row_actions(ui: &mut Ui, actions: &[&TreeActionVm], rename: Option<Id>, out: &mut Intents) {
    for each in actions.iter().rev() {
        match each {
            TreeActionVm::Action(action_vm) => {
                action(ui, action_vm, out);
            }
            TreeActionVm::Toggle(toggle) => {
                action(ui, &toggle.action, out);
            }
            TreeActionVm::Rename(label) => match rename {
                Some(id) => rename_button(ui, id, label),
                None => spacer(ui),
            },
        }
    }
}

/// The width `icons` icon buttons and `badge` after them take, with the gaps between.
fn trailing_width(ui: &Ui, icons: usize, badge: Option<&BadgeVm>) -> f32 {
    let badge = badge.map_or(0.0, |badge| super::badge_size(ui, &badge.label).x + GAP);
    actions_width(icons) + badge
}

/// The width `n` icon buttons take, with their gaps.
fn actions_width(n: usize) -> f32 {
    n as f32 * (ICON + GAP)
}

/// A row of the tree at `depth`, named by its row id: `add` lays
/// out its parts from the left, after the indent. Selected, hovered where it does something
/// (`active`) or with its menu open, its band is highlighted, its actions included. Returns the
/// row's response with its main button's: a click anywhere on it but its other controls is the
/// button's, and a secondary click opens its menu.
fn row(
    ui: &mut Ui,
    row_id: &str,
    depth: usize,
    selected: bool,
    active: bool,
    add: impl FnOnce(&mut Ui) -> Option<Response>,
) -> Response {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), ROW), Sense::hover());
    let response = ui.interact(rect, Id::unique(ids::TREE).with(row_id), Sense::click());
    let band = band(rect);
    let menu = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&response));
    let hovered = menu || (active && ui.rect_contains_pointer(band));
    paint_item(ui, band, ItemVariant::Sidebar, hovered, selected);
    let mut child =
        ui.new_child(UiBuilder::new().max_rect(band).layout(Layout::left_to_right(Align::Center)));
    child.set_clip_rect(band.intersect(ui.clip_rect()));
    child.spacing_mut().item_spacing.x = GAP;
    child.add_space(INDENT * depth as f32);
    match add(&mut child) {
        Some(button) => response.union(button),
        None => response,
    }
}

/// A row's band: its rect less its inset at each end, where its highlight is and where the
/// pointer counts as over it.
fn band(rect: Rect) -> Rect {
    rect.shrink2(Vec2::new(ROW_INSET, 0.0))
}

/// Whether the pointer is over the row about to be laid out in `ui` (as [`row`] will highlight
/// it): its actions show where its value is.
fn next_row_hovered(ui: &Ui) -> bool {
    let next = Rect::from_min_size(ui.cursor().min, Vec2::new(ui.available_width(), ROW));
    ui.rect_contains_pointer(band(next))
}

/// The colour of a row's text and icons: the accent's while it is active or highlighted for the
/// pointer, faint while it is muted.
fn text_colour(ui: &Ui, active: bool, faint: bool) -> Color32 {
    let t = theme::tokens(ui.ctx());
    let colour = match active || ui.rect_contains_pointer(ui.max_rect()) {
        true => t.sidebar_accent_foreground,
        false => t.sidebar_foreground,
    };
    match faint {
        true => colour.gamma_multiply(opacity::FAINT),
        false => colour,
    }
}

/// A row label's font: medium while it is active.
fn label_font(active: bool) -> FontId {
    match active {
        true => theme::medium(theme::size::XS),
        false => theme::regular(theme::size::XS),
    }
}

/// Paints `text` from `left`, centred on `rect`'s height, cut to `room`.
fn paint_label(ui: &Ui, rect: Rect, left: f32, room: f32, text: &str, font: FontId, colour: Color32) {
    let galley = super::truncated(ui, text, font, colour, room);
    super::paint_text_start(
        ui.painter(),
        Rect::from_x_y_ranges(left..=rect.right(), rect.y_range()),
        galley,
        colour,
    );
}

/// The empty place of an icon button a row leaves out.
fn spacer(ui: &mut Ui) {
    ui.allocate_exact_size(Vec2::splat(ICON), Sense::hover());
}

/// The empty place where a row has no chevron.
fn chevron_spacer(ui: &mut Ui) {
    ui.allocate_exact_size(CHEVRON, Sense::hover());
}

/// The chevron that opens and closes a row ("Collapse Setup 1"): a ghost button as narrow as its
/// glyph, so the row's icon follows it closely.
fn chevron(ui: &mut Ui, tree: &Tree, row: &str, label: &str, open: bool) {
    let glyph = match open {
        true => IconId::ChevronDown,
        false => IconId::ChevronRight,
    };
    let label = chevron_label(open, label);
    let (rect, response) = ui.allocate_exact_size(CHEVRON, Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), &label));
    let nudge = super::paint_button_frame(ui, &response, ButtonVariant::Ghost, rect, ButtonSize::Sm);
    let at = Rect::from_center_size(rect.center() + nudge, Vec2::splat(icon::SM));
    super::paint_lucide(ui.painter(), at, glyph, theme::tokens(ui.ctx()).foreground);
    let response = super::tooltip(response, &label, RectAlign::TOP);
    if response.clicked() {
        tree.set_open(ui, row, !open);
    }
}

/// A row's action (a small ghost icon button), its own icon.
fn action(ui: &mut Ui, action: &ActionVm, out: &mut Intents) -> Response {
    super::action_icon_button(ui, ACTION_ICON, action, ButtonVariant::Ghost, ButtonSize::Sm, out)
}

/// An eye: all its commands at once.
fn eye(ui: &mut Ui, vm: &EyeVm, out: &mut Intents) {
    action(ui, &vm.action, out);
}

/// What is being worked out for a row, at its end: a spinner, named `label`.
fn row_spinner(ui: &mut Ui, label: &str) {
    let t = theme::tokens(ui.ctx());
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(ICON), Sense::hover());
    super::paint_spinner(
        ui,
        Rect::from_center_size(rect.center(), Vec2::splat(icon::MD)),
        t.muted_foreground,
    );
    super::tooltip(response, label, RectAlign::TOP);
}

// ---------------------------------------------------------------------------------------------
// The row's button and its value

/// What a row's button shows: its icon, its name, its value at its end (a position's) and its
/// tooltip.
struct ButtonParts<'a> {
    icon: IconId,
    swatch: Option<&'a Finish>,
    label: &'a str,
    value: Option<&'a TreeValueVm>,
    title: &'a str,
}

/// The row's main button, named for the row `row`:
/// its icon and label, a medium label while `active`, faint while `faint`; its value at its right
/// end, always whole: the name takes the room it leaves and is cut short before the value is. The row draws the highlight. It
/// takes the width the trailing parts leave (`trailing`, measured from the right).
fn button(
    ui: &mut Ui,
    row: &str,
    parts: &ButtonParts<'_>,
    (active, faint): (bool, bool),
    trailing: f32,
) -> Response {
    let width = (ui.available_width() - trailing).max(ICON);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, ROW), Sense::hover());
    let response = ui.interact(rect, Id::unique(ids::TREE).with(row).with("button"), Sense::click());
    let colour = text_colour(ui, active, faint);
    let at = Rect::from_center_size(
        egui::pos2(rect.left() + BUTTON_ICON / 2.0, rect.center().y),
        Vec2::splat(BUTTON_ICON),
    );
    match parts.swatch {
        Some(finish) => super::paint_material_swatch(ui.painter(), at, finish),
        None => super::paint_lucide(ui.painter(), at, parts.icon, colour),
    }
    let left = at.right() + BUTTON_GAP;
    let right = rect.right() - BUTTON_PAD;
    let font = label_font(active);
    let value = parts.value.and_then(|value| value_galley(ui, value));
    let used = match value {
        Some(galley) => {
            let width = galley.size().x;
            let at = egui::pos2(right - width, rect.center().y - galley.size().y / 2.0);
            ui.painter().galley(at, galley, colour);
            width + BUTTON_GAP
        }
        None => 0.0,
    };
    paint_label(ui, rect, left, right - used - left, parts.label, font, colour);
    super::tooltip(response, parts.title, RectAlign::TOP_START)
}

/// A position's value as the tree shows it: X, Y and Z as every read-only position is shown
/// (`xyz_galley`); None for any other value.
fn value_galley(ui: &Ui, value: &TreeValueVm) -> Option<Arc<Galley>> {
    match value {
        TreeValueVm::Axes(xyz) => Some(super::xyz_galley(ui, xyz)),
        TreeValueVm::Tool(_) => None,
    }
}

// ---------------------------------------------------------------------------------------------
// The tool column

/// The room a tool row keeps at its end for its tool or its actions, as wide both ways so its
/// name keeps its width: the tool column (while it shows) or its actions, whichever is wider.
fn tool_slot(tree: &Tree, actions: &[&TreeActionVm], hovered: bool) -> f32 {
    let actions = actions_width(actions.len());
    match (tree.tool > 0.0, hovered) {
        (true, _) => (tree.tool + GAP).max(actions),
        (false, true) => actions,
        (false, false) => 0.0,
    }
}

/// The width `vm` takes in the tool column, uncut: its picture, its text and its "+1".
fn tool_width(ui: &Ui, vm: &TreeToolVm) -> f32 {
    let t = theme::tokens(ui.ctx());
    let text =
        ui.painter().layout_no_wrap(vm.text.clone(), theme::regular(theme::size::XS), t.foreground).size().x;
    let more = vm.more.as_deref().map_or(0.0, |more| {
        GAP + ui.painter().layout_job(super::numeric_text(more, theme::size::XS, t.foreground)).size().x
    });
    TOOL_TEXT_AT + text + more
}

/// `vm` in the tool column, `column` wide at the right end of a `slot` (less its gap): its
/// picture (a wrench without one), its text cut to fit and "+1" for more tools; faint with its
/// row.
fn tool_cell(ui: &mut Ui, vm: &TreeToolVm, slot: f32, column: f32, faint: bool) {
    let t = theme::tokens(ui.ctx());
    let colour = match faint {
        true => t.muted_foreground.gamma_multiply(opacity::FAINT),
        false => t.muted_foreground,
    };
    let (slot_rect, _) = ui.allocate_exact_size(Vec2::new((slot - GAP).max(0.0), ROW), Sense::hover());
    let rect = Rect::from_x_y_ranges((slot_rect.right() - column)..=slot_rect.right(), slot_rect.y_range());
    let picture =
        Rect::from_min_size(egui::pos2(rect.left(), rect.center().y - TOOL_PICTURE.y / 2.0), TOOL_PICTURE);
    let look = MediaLook::new(ui.ctx(), Color32::TRANSPARENT).with_tool(ToolFrame::Whole);
    paint_tool_media(ui.painter(), picture, vm.picture.as_ref(), look);
    let mut right = rect.right();
    if let Some(more) = &vm.more {
        let galley = ui.painter().layout_job(super::numeric_text(more, theme::size::XS, colour));
        right -= galley.size().x;
        ui.painter().galley(egui::pos2(right, rect.center().y - galley.size().y / 2.0), galley, colour);
        right -= GAP;
    }
    let left = rect.left() + TOOL_TEXT_AT;
    paint_label(ui, rect, left, right - left, &vm.text, theme::regular(theme::size::XS), colour);
}

// ---------------------------------------------------------------------------------------------
// Renaming

/// How a name renamed in place looks: in place of the name, all of it selected.
fn inline() -> TextLook {
    TextLook { inline: true, ..TextLook::default() }
}

/// Whether the name `id` names is being edited in place.
fn renaming(ui: &Ui, id: Id) -> bool {
    ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false)
}

/// Opens the name `id` names for editing.
fn start_rename(ui: &Ui, id: Id) {
    ui.data_mut(|d| d.insert_temp(id, true));
}

/// The pencil that opens a name for editing (`PencilLine`), named `label`.
fn rename_button(ui: &mut Ui, id: Id, label: &str) {
    let response = super::icon_button(ui, IconId::PencilLine, label, ButtonVariant::Ghost, ButtonSize::Sm);
    if response.clicked() {
        start_rename(ui, id);
    }
    super::tooltip(response, label, RectAlign::TOP);
}
