//! The one modal dialog host: each dialog is drawn by its own file (`show`). The host owns what
//! every dialog shares, from one table ([`chrome`]): its width (and height, for the sidebar
//! dialogs), its padding and the gap between its parts, and the close button at its corner (a small ghost
//! button). A dialog lays out only its own contents with [`header`], [`footer`],
//! [`body_scroll`] and, for the sidebar dialogs, [`sidebar_layout`].
//!
//! Escape or a click outside closes a dialog as its close or cancelling button would
//! (`DialogVm::dismiss`); never the click that brings the window forward, and no click outside one
//! that came from outside the app (`DialogVm::outside_closes`). A dialog that decides itself
//! (`dismiss` is None) asks [`close_requested`]. Stop stays clickable above every dialog.

mod add_operation;
mod agents;
mod configuration;
mod confirm;
mod connect;
pub(crate) mod design_rules;
mod error_report;
mod fusion;
mod glossary;
mod height_map;
mod import;
mod licenses;
mod load_issues;
mod materials;
mod models;
mod nc_source;
mod pcb;
mod probing;
mod save_anchor;
mod set_work_offset;
mod settings;
mod tool_change;
mod tool_library;
mod workspace_settings;
mod write_anchors;

use egui::{
    Align, Area, Context, CornerRadius, Frame, Id, Label, Layout, Modal, Order, Rect, RichText, Sense,
    Stroke, Ui, UiBuilder, Vec2, pos2,
};
use openspindle_present::{ActionVm, ConfirmVm, DialogVm, HeaderVm, IconId, StatusVm};

use crate::theme::{self, ControlSize, icon, space, stroke};
use crate::widgets::{self, ButtonVariant, action_button};
use crate::{Intents, ids};

/// A dialog's outer width.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum DialogWidth {
    /// 384 pt: a question, a small dialog.
    Sm,
    /// 512 pt.
    Lg,
    /// 576 pt: the default.
    Xl,
    /// 672 pt.
    Xl2,
    /// 768 pt: a wide dialog.
    Wide,
    /// 1180 pt: the tool library.
    Full,
}

impl DialogWidth {
    pub(crate) const fn outer(self) -> f32 {
        match self {
            Self::Sm => 384.0,
            Self::Lg => 512.0,
            Self::Xl => 576.0,
            Self::Xl2 => 672.0,
            Self::Wide => 768.0,
            Self::Full => 1180.0,
        }
    }
}

/// What the host draws around a dialog's contents.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Chrome {
    pub(crate) width: DialogWidth,
    /// The outer height of a dialog that has one, at most 85 % of the
    /// window's.
    pub(crate) height: Option<f32>,
    /// 16 pt, or none for a dialog that lays out its own edges (a sidebar).
    pub(crate) padding: f32,
    /// 16 pt between a dialog's parts, 12 pt in a question.
    pub(crate) gap: f32,
    /// The close button at its corner; questions have none.
    pub(crate) close: bool,
}

impl Chrome {
    const fn dialog(width: DialogWidth) -> Self {
        Self { width, height: None, padding: PADDING, gap: space::S4, close: true }
    }

    const fn question(width: DialogWidth) -> Self {
        Self { width, height: None, padding: PADDING, gap: space::S3, close: false }
    }

    const fn sidebar(width: DialogWidth, height: f32) -> Self {
        Self { width, height: Some(height), padding: 0.0, gap: 0.0, close: true }
    }

    /// The width a dialog's contents get.
    pub(crate) fn content_width(self) -> f32 {
        self.width.outer() - 2.0 * self.padding
    }
}

/// The padding around a dialog's contents.
const PADDING: f32 = space::S4;
/// The close button's inset from the dialog's corner and its size.
const CLOSE_INSET: f32 = space::S2;
const CLOSE_SIZE: ControlSize = ControlSize::Sm;
/// How long after the window comes forward a click outside a dialog is the click that brought
/// it, s.
const FOCUS_CLICK: f64 = 0.5;
/// A dialog's tallest share of the window, and what the body's scroll area leaves of it for the
/// header and footer.
const MAX_HEIGHT_SHARE: f32 = 0.85;
const BODY_RESERVE: f32 = theme::width::BODY_RESERVE;
/// The scroll area's room for its bar at the end.
const SCROLL_GUTTER: f32 = space::S3;

/// Each dialog's chrome, as its dialog lays it out.
pub(crate) fn chrome(dialog: &DialogVm) -> Chrome {
    use DialogWidth::*;
    match dialog {
        DialogVm::Settings(_) => Chrome::sidebar(Xl2, 480.0),
        DialogVm::WorkspaceSettings(_) => Chrome::sidebar(Wide, 560.0),
        DialogVm::ToolLibrary(_) => Chrome::sidebar(Full, 780.0),
        // The pairing code is its own dialog (not the default width).
        DialogVm::Fusion(vm) if matches!(vm.face, openspindle_present::FusionFaceVm::Pairing(_)) => {
            Chrome::dialog(Xl)
        }
        DialogVm::Confirm(_) | DialogVm::SaveAsAnchor(_) | DialogVm::WriteAnchors(_) => Chrome::question(Sm),
        DialogVm::LoadIssues(_) => Chrome::question(Lg),
        // Closing it leaves the machine waiting; the Job toolbar keeps Tool Installed.
        DialogVm::PcbTool(_) | DialogVm::ToolChange(_) => Chrome::dialog(Sm),
        DialogVm::Agents(_) => Chrome::dialog(Lg),
        DialogVm::Connect(_)
        | DialogVm::SetWorkOffset(_)
        | DialogVm::ErrorReport(_)
        | DialogVm::Licenses(_)
        | DialogVm::DesignRules(_) => Chrome::dialog(Xl),
        DialogVm::HeightMap(_)
        | DialogVm::Configuration(_)
        | DialogVm::Models(_)
        | DialogVm::AddOperation(_)
        | DialogVm::Probing(_)
        | DialogVm::NcSource(_)
        | DialogVm::Import(_)
        | DialogVm::Fusion(_)
        | DialogVm::Pcb(_)
        | DialogVm::Glossary(_)
        | DialogVm::Materials(_) => Chrome::dialog(Wide),
    }
}

/// Where the host keeps what it knows across frames; salted by what it is.
fn key(what: &str) -> Id {
    Id::unique(ids::DIALOG).with(what)
}

/// Shows `dialog`, if any; `stop` is the header's Stop and where it is, drawn again above the
/// dialog's backdrop so Stop stays clickable while a dialog is open.
pub fn show(ctx: &Context, dialog: Option<&DialogVm>, stop: Option<(&ActionVm, Rect)>, out: &mut Intents) {
    let Some(dialog) = dialog else {
        ctx.data_mut(|d| d.remove::<Opened>(key("opened")));
        return;
    };
    track_opening(ctx, dialog);
    ctx.data_mut(|d| d.remove::<f32>(key("title_y")));
    let chrome = chrome(dialog);
    let frame = frame(ctx, chrome);
    ctx.data_mut(|d| d.insert_temp(key("hosted"), chrome.close));
    let response = Modal::new(Id::unique(ids::DIALOG)).frame(frame).show(ctx, |ui| {
        ui.set_width(chrome.content_width());
        if let Some(height) = chrome.height {
            let outer = height.min(ctx.content_rect().height() * MAX_HEIGHT_SHARE);
            ui.set_height(outer - 2.0 * chrome.padding);
        }
        ui.spacing_mut().item_spacing.y = chrome.gap;
        body(ui, dialog, out);
        let whole = ui.min_rect().expand(chrome.padding);
        ui.data_mut(|d| d.insert_temp(key("rect"), whole));
        if chrome.close {
            close_button(ui, whole, dialog.dismiss(), out);
        }
    });
    ctx.data_mut(|d| d.remove::<bool>(key("hosted")));
    if let Some((action, rect)) = stop {
        Area::new(key("stop"))
            .order(Order::Tooltip)
            .fixed_pos(rect.min)
            .show(ctx, |ui| action_button(ui, action, ButtonVariant::Destructive, out));
    }
    let escaped = ctx.input(|i| i.key_pressed(egui::Key::Escape));
    let outside = response.should_close() && !escaped && dialog.outside_closes() && !just_focused(ctx);
    if (escaped || outside)
        && let Some(dismiss) = dialog.dismiss()
    {
        out.extend(dismiss.commands().cloned());
    }
}

/// The frame of a dialog with `chrome` (the popover's ground, a ring and the large radius, padded).
fn frame(ctx: &Context, chrome: Chrome) -> Frame {
    let t = theme::tokens(ctx);
    Frame::new()
        .fill(t.popover)
        .stroke(Stroke::new(stroke::BORDER, t.ring()))
        .corner_radius(t.radius.xl)
        .inner_margin(theme::pad(chrome.padding))
}

/// A question over the dialog on show, or over a page (a question nested in a dialog), in the
/// host's look for one: the title and its body, then the buttons, the confirming one last and
/// destructive when `vm.destructive`. Returns the index in `vm.actions` of the button clicked,
/// or 0, the cancelling one, for Escape or a click outside (`vm.outside_closes` off: only
/// Escape); None while it waits. It emits nothing: the caller answers.
pub(crate) fn question(ui: &Ui, id: Id, vm: &ConfirmVm) -> Option<usize> {
    let buttons: Vec<Answer<'_>> = vm
        .actions
        .iter()
        .map(|action| Answer { label: action.label(), tip: action.tip(), enabled: action.enabled() })
        .collect();
    ask(ui, id, &vm.title, Some(&vm.body), &buttons, vm.destructive, vm.outside_closes)
}

/// A button of a nested question.
#[derive(Clone, Copy)]
pub(crate) struct Answer<'a> {
    pub(crate) label: &'a str,
    /// Why it is disabled, if it is.
    pub(crate) tip: Option<&'a str>,
    pub(crate) enabled: bool,
}

/// [`question`] over its parts: the index in `buttons` clicked, 0 for Escape or a click outside
/// (when `outside_closes`).
pub(crate) fn ask(
    ui: &Ui,
    id: Id,
    title: &str,
    body: Option<&str>,
    buttons: &[Answer<'_>],
    destructive: bool,
    outside_closes: bool,
) -> Option<usize> {
    let look = Chrome::question(DialogWidth::Sm);
    let response = Modal::new(id).frame(frame(ui.ctx(), look)).show(ui.ctx(), |ui| {
        ui.set_width(look.content_width());
        ui.spacing_mut().item_spacing.y = look.gap;
        header(ui, title, body);
        let primary = match destructive {
            true => ButtonVariant::Destructive,
            false => ButtonVariant::Default,
        };
        footer_row(
            ui,
            |_| {},
            |ui| {
                let mut clicked = None;
                for (i, answer) in buttons.iter().enumerate().rev() {
                    let variant = if i + 1 == buttons.len() { primary } else { ButtonVariant::Outline };
                    let response = ui
                        .add_enabled_ui(answer.enabled, |ui| widgets::button(ui, answer.label, variant))
                        .inner;
                    let response = match answer.tip {
                        Some(tip) => widgets::tooltip(response, tip, egui::RectAlign::TOP),
                        None => response,
                    };
                    if response.clicked() {
                        clicked = Some(i);
                    }
                }
                clicked
            },
        )
    });
    let escaped = ui.ctx().input(|i| i.key_pressed(egui::Key::Escape));
    let outside = response.should_close() && (escaped || outside_closes);
    match (response.inner, outside) {
        (Some(answer), _) => Some(answer),
        (None, true) if !buttons.is_empty() => Some(0),
        (None, _) => None,
    }
}

/// The close button at the dialog's corner (a small ghost button): it emits
/// `close`, or, for a dialog that decides itself how it closes, asks it ([`close_requested`]).
fn close_button(ui: &mut Ui, whole: Rect, close: Option<&ActionVm>, out: &mut Intents) {
    let size = CLOSE_SIZE.height();
    let title_y = ui.data(|d| d.get_temp::<f32>(key("title_y")));
    let top = title_y.map_or(whole.top() + CLOSE_INSET, |y| y - size / 2.0);
    let at = pos2(whole.right() - CLOSE_INSET - size, top);
    let rect = Rect::from_min_size(at, Vec2::splat(size));
    let mut corner = ui.new_child(UiBuilder::new().max_rect(rect));
    match close {
        Some(close) => {
            widgets::action_icon_button(&mut corner, IconId::X, close, ButtonVariant::Ghost, CLOSE_SIZE, out);
        }
        None => {
            let response =
                widgets::icon_button(&mut corner, IconId::X, CLOSE, ButtonVariant::Ghost, CLOSE_SIZE);
            if response.clicked() {
                ui.data_mut(|d| d.insert_temp(key("x"), true));
            }
            widgets::tooltip(response, CLOSE, egui::RectAlign::TOP);
        }
    }
}

/// The close button's name where the dialog's view model has no close action (Close, read by screen readers only).
const CLOSE: &str = openspindle_present::CLOSE;

/// The dialog on show and the pass it was last drawn in.
#[derive(Clone, Copy, PartialEq)]
struct Opened {
    kind: std::mem::Discriminant<DialogVm>,
    pass: u64,
    /// Whether it opened in this pass.
    now: bool,
}

/// Notes whether `dialog` opened in this pass: another dialog, or none, was shown before it.
fn track_opening(ctx: &Context, dialog: &DialogVm) {
    let pass = ctx.cumulative_pass_nr();
    let kind = std::mem::discriminant(dialog);
    let id = key("opened");
    let before = ctx.data(|d| d.get_temp::<Opened>(id));
    let now = match before {
        Some(before) if before.kind == kind && before.pass + 1 >= pass => before.now && before.pass == pass,
        _ => true,
    };
    ctx.data_mut(|d| d.insert_temp(id, Opened { kind, pass, now }));
}

/// Whether the dialog on show opened in this pass, so what it keeps while open (a draft, the page
/// it shows) starts over. A dialog keeps such state in temp data and clears it when this is true.
pub(crate) fn just_opened(ui: &Ui) -> bool {
    ui.ctx().data(|d| d.get_temp::<Opened>(key("opened"))).is_some_and(|o| o.now)
}

/// Whether the window came forward just now: the click that did it answers nothing.
fn just_focused(ctx: &Context) -> bool {
    let id = key("focused");
    let (focused, now) = ctx.input(|i| (i.viewport().focused.unwrap_or(true), i.time));
    let (was, since) = ctx.data(|d| d.get_temp::<(bool, f64)>(id)).unwrap_or((true, f64::NEG_INFINITY));
    let since = if focused && !was { now } else { since };
    ctx.data_mut(|d| d.insert_temp(id, (focused, since)));
    now - since < FOCUS_CLICK
}

/// For a dialog that decides itself how it closes (its `dismiss` is None): whether Escape was
/// pressed (taken, so a question it opens does not see it) or the backdrop clicked, as the host
/// closes the others.
pub(crate) fn close_requested(ui: &Ui) -> bool {
    let ctx = ui.ctx();
    if ctx.data_mut(|d| d.remove_temp::<bool>(key("x"))).unwrap_or(false) {
        return true;
    }
    if ctx.memory(|m| m.top_modal_layer()) != Some(ui.layer_id()) {
        return false;
    }
    if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
        return true;
    }
    let Some(whole) = ui.data(|d| d.get_temp::<Rect>(key("rect"))) else { return false };
    let click = ctx.input(|i| i.pointer.primary_clicked().then(|| i.pointer.interact_pos()).flatten());
    click.is_some_and(|pos| !whole.contains(pos) && ctx.layer_id_at(pos) == Some(ui.layer_id()))
        && !just_focused(ctx)
}

/// The dialog's contents, by the file that draws it.
fn body(ui: &mut Ui, dialog: &DialogVm, out: &mut Intents) {
    match dialog {
        DialogVm::Settings(vm) => settings::show(ui, vm, out),
        DialogVm::ToolLibrary(vm) => tool_library::show(ui, vm, out),
        DialogVm::Materials(vm) => materials::show(ui, vm, out),
        DialogVm::Connect(vm) => connect::show(ui, vm, out),
        DialogVm::Confirm(vm) => confirm::show(ui, vm, out),
        DialogVm::SetWorkOffset(vm) => set_work_offset::show(ui, vm, out),
        DialogVm::HeightMap(vm) => height_map::show(ui, vm, out),
        DialogVm::Configuration(vm) => configuration::show(ui, vm, out),
        DialogVm::SaveAsAnchor(vm) => save_anchor::show(ui, vm, out),
        DialogVm::WriteAnchors(vm) => write_anchors::show(ui, vm, out),

        DialogVm::Models(vm) => models::show(ui, vm, out),
        DialogVm::AddOperation(vm) => add_operation::show(ui, vm, out),
        DialogVm::Probing(vm) => probing::show(ui, vm, out),
        DialogVm::NcSource(vm) => nc_source::show(ui, vm, out),
        DialogVm::Import(vm) => import::show(ui, vm, out),
        DialogVm::Fusion(vm) => fusion::show(ui, vm, out),
        DialogVm::Pcb(vm) => pcb::show(ui, vm, out),
        DialogVm::PcbTool(vm) => pcb::show_tool(ui, vm, out),
        DialogVm::WorkspaceSettings(vm) => workspace_settings::show(ui, vm, out),
        DialogVm::DesignRules(vm) => design_rules::show(ui, vm, out),
        DialogVm::ErrorReport(vm) => error_report::show(ui, vm, out),
        DialogVm::LoadIssues(vm) => load_issues::show(ui, vm, out),
        DialogVm::Glossary(vm) => glossary::show(ui, vm, out),
        DialogVm::Licenses(vm) => licenses::show(ui, vm, out),
        DialogVm::Agents(vm) => agents::show(ui, vm, out),
        DialogVm::ToolChange(vm) => tool_change::show(ui, vm, out),
    }
}

/// A dialog's title in medium text, leaving room for the close button at the corner.
pub(crate) fn title_row(ui: &mut Ui, title: &str) {
    let t = theme::tokens(ui.ctx());
    let font = theme::medium(theme::size::SM);
    let shown = ui.scope(|ui| {
        ui.set_max_width(ui.available_width() - space::S6);
        let text = RichText::new(title).font(font.clone()).color(t.popover_foreground);
        ui.add(egui::Label::new(text).wrap())
    });
    // The close button shares this line: centred on the title's first row.
    let row = ui.fonts_mut(|f| f.row_height(&font));
    let centre = shown.inner.rect.top() + row / 2.0;
    ui.data_mut(|d| {
        if d.get_temp::<f32>(key("title_y")).is_none() {
            d.insert_temp(key("title_y"), centre);
        }
    });
}

/// A dialog's header: its title, and its description when it has one (small, relaxed, muted).
pub(crate) fn header(ui: &mut Ui, title: &str, description: Option<&str>) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = space::S1;
        title_row(ui, title);
        if let Some(description) = description.filter(|d| !d.is_empty()) {
            description_text(ui, description);
        }
    });
}

/// A header (`widgets::card_header`'s row, as a dialog's): its media, title (explained by its
/// hint) and status in one row, its actions and close at the row's end, then its description.
/// In a dialog the host draws the close from `DialogVm::dismiss`, so
/// the header leaves room for it and `HeaderVm::close` stays None; a floating card (help) has
/// `close` Some and draws it itself.
pub(crate) fn header_vm(ui: &mut Ui, vm: &HeaderVm, out: &mut Intents) {
    let t = theme::tokens(ui.ctx());
    let hosted = ui.ctx().data(|d| d.get_temp::<bool>(key("hosted"))).unwrap_or(false);
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = space::S1;
        let reserve = match (hosted, &vm.close) {
            (true, None) => space::S6,
            _ => 0.0,
        };
        let height = match vm.media {
            Some(_) => MEDIA_SIZE,
            None => ControlSize::Sm.height(),
        };
        let size = Vec2::new(ui.available_width() - reserve, height);
        let row = ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |ui| {
            ui.set_min_height(height);
            ui.spacing_mut().item_spacing.x = space::S2;
            if let Some(media) = &vm.media {
                ui.spacing_mut().item_spacing.x = space::S4;
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(MEDIA_SIZE), Sense::hover());
                let look = widgets::MediaLook::new(ui.ctx(), t.popover);
                widgets::paint_media(ui.painter(), rect, media, look);
                ui.spacing_mut().item_spacing.x = space::S2;
            }
            let text =
                RichText::new(&vm.title).font(theme::medium(theme::size::SM)).color(t.popover_foreground);
            // A title with nothing at the row's end wraps; beside controls it is cut short.
            let alone = vm.status.is_none() && vm.actions.is_empty() && vm.close.is_none();
            let label = match alone {
                true => Label::new(text).wrap(),
                false => Label::new(text).truncate(),
            };
            let title = ui.add(label.sense(Sense::hover()));
            if let Some(hint) = &vm.hint {
                widgets::tooltip(title, hint, egui::RectAlign::TOP);
            }
            if let Some(status) = &vm.status {
                status_of(ui, status);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = space::S1;
                if let Some(close) = &vm.close {
                    let size = ControlSize::Sm;
                    widgets::action_icon_button(ui, IconId::X, close, ButtonVariant::Ghost, size, out);
                }
                for action in vm.actions.iter().rev() {
                    match action.icon() {
                        Some(icon) => {
                            let size = ControlSize::Sm;
                            widgets::action_icon_button(ui, icon, action, ButtonVariant::Ghost, size, out);
                        }
                        None => {
                            action_button(ui, action, ButtonVariant::Ghost, out);
                        }
                    }
                }
            });
        });
        if hosted {
            // The host's close button shares this line: centred on it.
            let centre = row.response.rect.center().y;
            ui.data_mut(|d| d.insert_temp(key("title_y"), centre));
        }
        if let Some(description) = vm.description.as_deref().filter(|d| !d.is_empty()) {
            description_text(ui, description);
        }
    });
}

/// A header's media box, on its muted ground.
const MEDIA_SIZE: f32 = icon::XXL;

/// What follows a header's title: a badge, work under way, or a line in its severity's colour.
fn status_of(ui: &mut Ui, status: &StatusVm) {
    match status {
        StatusVm::Badge(badge) => {
            widgets::badge_vm(ui, badge);
        }
        StatusVm::Loading(loading) => {
            widgets::busy(ui, loading);
        }
        StatusVm::Line(line) => {
            widgets::status_text(ui, line);
        }
    }
}

/// A dialog's description.
pub(crate) fn description_text(ui: &mut Ui, description: &str) {
    widgets::muted_relaxed(ui, description);
}

/// The buttons at the end of the dialog: every one outlined
/// but the last, the primary one, drawn as `primary` (Default, or Destructive for a question
/// that destroys something).
pub(crate) fn footer(ui: &mut Ui, actions: &[&ActionVm], primary: ButtonVariant, out: &mut Intents) {
    footer_row(
        ui,
        |_| {},
        |ui| {
            let Some((last, rest)) = actions.split_last() else { return };
            action_button(ui, last, primary, out);
            for action in rest.iter().rev() {
                action_button(ui, action, ButtonVariant::Outline, out);
            }
        },
    );
}

/// The footer's row, a control high and the dialog's width: `start`
/// lays out from its start (a secondary action, a status), `end` from its end, so `end` adds the
/// primary (last) button first.
pub(crate) fn footer_row<R>(ui: &mut Ui, start: impl FnOnce(&mut Ui), end: impl FnOnce(&mut Ui) -> R) -> R {
    let size = Vec2::new(ui.available_width(), theme::CONTROL_HEIGHT);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let mut left = ui.new_child(UiBuilder::new().max_rect(rect).layout(Layout::left_to_right(Align::Center)));
    left.spacing_mut().item_spacing.x = space::S2;
    start(&mut left);
    let mut right =
        ui.new_child(UiBuilder::new().max_rect(rect).layout(Layout::right_to_left(Align::Center)));
    right.spacing_mut().item_spacing.x = space::S2;
    end(&mut right)
}

/// A dialog's scrolling body: at most 85 % of the window less the header and footer, its
/// contents clear of the scroll bar.
pub(crate) fn body_scroll<R>(ui: &mut Ui, id: Id, add: impl FnOnce(&mut Ui) -> R) -> R {
    let max = ui.ctx().content_rect().height() * MAX_HEIGHT_SHARE - BODY_RESERVE;
    // The modal's area offers what is left below where it first stood, not the window: a body
    // taller than its room keeps its full height (`min_scrolled_height`) and the area re-centres.
    egui::ScrollArea::vertical()
        .id_salt(id)
        .max_height(max)
        .min_scrolled_height(max)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            ui.set_max_width(ui.available_width() - SCROLL_GUTTER);
            add(ui)
        })
        .inner
}

/// A page in a sidebar dialog's sidebar.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SidebarPage<'a> {
    pub(crate) icon: IconId,
    pub(crate) label: &'a str,
}

/// A sidebar dialog (a dialog without padding, its sidebar 192 pt wide): the sidebar
/// with `title` and a button per page, `active` shown, at its start, a rule after it; returns the
/// page clicked and the rest of the dialog for the page.
pub(crate) fn sidebar_layout(
    ui: &mut Ui,
    title: &str,
    pages: &[SidebarPage<'_>],
    active: usize,
) -> (Option<usize>, Rect) {
    let t = theme::tokens(ui.ctx());
    let whole = ui.max_rect();
    ui.allocate_rect(whole, Sense::hover());
    let sidebar = Rect::from_min_size(whole.min, Vec2::new(SIDEBAR_WIDTH, whole.height()));
    let radius = t.radius.xl;
    let start = CornerRadius { nw: radius, sw: radius, ne: 0, se: 0 };
    ui.painter().rect_filled(sidebar, start, t.sidebar);
    ui.painter().vline(sidebar.right(), sidebar.y_range(), Stroke::new(stroke::BORDER, t.border));
    // The sidebar is inset `space::S2`; its title and groups are inset again, its rows 1 pt apart.
    let mut side = ui
        .new_child(UiBuilder::new().max_rect(sidebar.shrink(space::S2)).layout(Layout::top_down(Align::Min)));
    side.spacing_mut().item_spacing.y = 0.0;
    side.add_space(space::S1);
    side.horizontal(|ui| {
        ui.add_space(space::S2);
        let text = RichText::new(title).font(theme::medium(theme::size::SM)).color(t.sidebar_foreground);
        ui.label(text);
    });
    side.add_space(space::S2 + space::S1);
    side.spacing_mut().item_spacing.y = stroke::BORDER;
    let mut clicked = None;
    for (i, page) in pages.iter().enumerate() {
        if widgets::sidebar_item(&mut side, page.icon, page.label, i == active).clicked() {
            clicked = Some(i);
        }
    }
    let page = Rect::from_min_max(pos2(sidebar.right() + stroke::BORDER, whole.top()), whole.max);
    (clicked, page)
}

/// The sidebar's width.
const SIDEBAR_WIDTH: f32 = theme::width::SIDEBAR;

/// A sidebar dialog's page: its heading in medium text, then the rest of `page` for its
/// contents.
pub(crate) fn sidebar_page(ui: &mut Ui, page: Rect, title: &str) -> Ui {
    let inner = Rect::from_min_max(page.min + Vec2::splat(PADDING), page.max - Vec2::splat(PADDING));
    let mut main = ui.new_child(UiBuilder::new().max_rect(inner).layout(Layout::top_down(Align::Min)));
    main.spacing_mut().item_spacing.y = space::S4;
    main.scope(|ui| {
        ui.set_max_width(inner.width() - space::S6);
        title_row(ui, title);
    });
    main
}

/// A sidebar dialog's page footer, under the rule across `page`: `start` and `end`
/// as [`footer_row`] lays them out. Call it on the `Ui` [`sidebar_page`] returned, with room for
/// [`SIDEBAR_FOOTER`] left under the page's contents.
pub(crate) fn sidebar_footer<R>(
    ui: &mut Ui,
    page: Rect,
    start: impl FnOnce(&mut Ui),
    end: impl FnOnce(&mut Ui) -> R,
) -> R {
    let t = theme::tokens(ui.ctx());
    ui.add_space(space::S4);
    widgets::paint_rule(ui.painter(), page.x_range(), ui.cursor().top(), t.border);
    ui.add_space(stroke::BORDER + space::S4);
    footer_row(ui, start, end)
}

/// The height [`sidebar_footer`] takes: its padding, rule and buttons.
pub(crate) const SIDEBAR_FOOTER: f32 = space::S4 + stroke::BORDER + space::S4 + theme::CONTROL_HEIGHT;
