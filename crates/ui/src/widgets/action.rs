//! Controls drawn from view models: a button, an icon button, a toolbar button or a menu row for
//! an `ActionVm` (enabled as its availability says, led by a spinner while it is pending, its
//! reason, else what it does, as the tooltip; a click emits its commands), a button for what a
//! view model builds from typed input, switches, badges and readings.

use egui::{Id, RectAlign, Response, Ui, Vec2};
use openspindle_present::{
    ActionVm, Availability, BadgeLeadVm, BadgeVm, CheckListVm, IconId, JobStatusVm, MenuEntryVm,
    SelectFieldVm, ToggleGroupVm, ToggleVm, Tone, reason_of,
};

use super::badge::{BadgeLead, BadgeVariant, badge_with};
use super::button::{ButtonLead, ButtonLook, ButtonSize, ButtonVariant, button_lead, icon_button_look};
use super::hint::hint_label;
use super::toggle_group::{Choice, ToggleGroupStyle};
use super::toolbar_button::toolbar_button_lead;
use super::tooltip;
use openspindle_app::Effect;

use crate::Intents;
use crate::theme::{self, line, space};

/// `action`'s tooltip on `response`: its reason while it is unavailable, else what it does.
pub fn reason_tooltip(response: Response, action: &ActionVm, align: RectAlign) -> Response {
    match action.tip() {
        Some(tip) => tooltip(response, tip, align),
        None => response,
    }
}

/// Emits `action`'s commands when `response` was clicked.
///
/// A press that lands while the action is unavailable still counts when the pointer is released on
/// the control and the action is available by then. A field commits what was typed in it when the
/// press elsewhere takes its focus, and that commit can be what makes the pressed control
/// available (Save Changes is blocked until a value is changed); the frame of the press drew the
/// control from the view model before the commit, so the press itself was refused.
fn emit(ui: &Ui, response: &Response, action: &ActionVm, out: &mut Intents) {
    if response.clicked() {
        out.extend(action.commands().cloned());
        return;
    }
    // Only the project's and the app's own commands: a press that began on a Run, a jog, a probe or
    // a homing while it was unavailable never fires it, whatever becomes available by the release.
    if action.commands().any(|command| matches!(command.effect(), Effect::Machine(_))) {
        return;
    }
    let armed = response.id.with("pressed while unavailable");
    let (pressed, released, down) =
        ui.input(|i| (i.pointer.primary_pressed(), i.pointer.primary_released(), i.pointer.primary_down()));
    let over = ui.rect_contains_pointer(response.rect);
    if !action.enabled() {
        if pressed && over {
            ui.data_mut(|d| d.insert_temp(armed, true));
        }
        return;
    }
    let was_armed = ui.data(|d| d.get_temp::<bool>(armed)).unwrap_or(false);
    if !was_armed {
        return;
    }
    if released && over {
        out.extend(action.commands().cloned());
    }
    if released || !down {
        ui.data_mut(|d| d.remove_temp::<bool>(armed));
    }
}

/// What leads `action`'s label: a spinner while it is pending, else its icon.
fn lead_of(action: &ActionVm) -> Option<ButtonLead> {
    match (action.pending(), action.icon()) {
        (true, _) => Some(ButtonLead::Spinner),
        (false, Some(icon)) => Some(ButtonLead::Icon(icon)),
        (false, None) => None,
    }
}

/// What an icon-only control for `action` shows: a spinner while it is pending, else its own
/// icon or `icon`.
fn lead_of_icon(action: &ActionVm, icon: IconId) -> ButtonLead {
    match action.pending() {
        true => ButtonLead::Spinner,
        false => ButtonLead::Icon(action.icon().unwrap_or(icon)),
    }
}

/// A pressed action is drawn as the secondary variant.
fn variant_of_state(action: &ActionVm, variant: ButtonVariant) -> ButtonVariant {
    match action.pressed() {
        true => ButtonVariant::Secondary,
        false => variant,
    }
}

/// A text button for `action` at the default size; a click emits its commands.
pub fn action_button(ui: &mut Ui, action: &ActionVm, variant: ButtonVariant, out: &mut Intents) -> Response {
    action_button_sized(ui, action, variant, ButtonSize::Default, 0.0, out)
}

/// A text button for `action` at `size`, at least `width` wide (0 for its own width).
pub fn action_button_sized(
    ui: &mut Ui,
    action: &ActionVm,
    variant: ButtonVariant,
    size: ButtonSize,
    width: f32,
    out: &mut Intents,
) -> Response {
    let variant = variant_of_state(action, variant);
    let response = ui
        .add_enabled_ui(action.enabled(), |ui| {
            button_lead(ui, action.label(), lead_of(action), variant, size, width)
        })
        .inner;
    emit(ui, &response, action, out);
    reason_tooltip(response, action, RectAlign::TOP)
}

/// [`action_button`] whose tooltip opens below it, for a button at the window's top edge.
pub fn action_button_below(
    ui: &mut Ui,
    action: &ActionVm,
    variant: ButtonVariant,
    out: &mut Intents,
) -> Response {
    let variant = variant_of_state(action, variant);
    let response = ui
        .add_enabled_ui(action.enabled(), |ui| {
            button_lead(ui, action.label(), lead_of(action), variant, ButtonSize::Default, 0.0)
        })
        .inner;
    emit(ui, &response, action, out);
    reason_tooltip(response, action, RectAlign::BOTTOM_END)
}

/// A square icon button for `action` at `size`, `icon` unless the action has its own; its
/// tooltip is the reason, what it does or its label.
pub fn action_icon_button(
    ui: &mut Ui,
    icon: IconId,
    action: &ActionVm,
    variant: ButtonVariant,
    size: ButtonSize,
    out: &mut Intents,
) -> Response {
    action_icon_button_look(ui, icon, action, variant, ButtonLook::Plain, size, out)
}

/// [`action_icon_button`] in `look`: an overlay is translucent over a picture.
pub fn action_icon_button_look(
    ui: &mut Ui,
    icon: IconId,
    action: &ActionVm,
    variant: ButtonVariant,
    look: ButtonLook,
    size: ButtonSize,
    out: &mut Intents,
) -> Response {
    let lead = lead_of_icon(action, icon);
    let variant = variant_of_state(action, variant);
    let response = ui
        .add_enabled_ui(action.enabled(), |ui| {
            icon_button_look(ui, lead, action.label(), variant, look, size)
        })
        .inner;
    emit(ui, &response, action, out);
    tooltip(response, action.icon_tip(), RectAlign::TOP)
}

/// A toolbar button for `action` named `id` (pressed while the action is), `icon` unless the
/// action has its own; its tooltip is the reason while it is unavailable, else its label over what
/// it does (`ActionVm::tooltip`), else its label.
pub fn action_icon(ui: &mut Ui, id: Id, icon: IconId, action: &ActionVm, out: &mut Intents) -> Response {
    action_icon_sized(ui, id, icon, action, theme::ControlSize::Default, out)
}

/// [`action_icon`] at `size`.
pub fn action_icon_sized(
    ui: &mut Ui,
    id: Id,
    icon: IconId,
    action: &ActionVm,
    size: theme::ControlSize,
    out: &mut Intents,
) -> Response {
    let described = action.tooltip().filter(|_| action.enabled());
    if let Some(text) = described {
        let icon = action.icon().unwrap_or(icon);
        let response = super::toolbar_button::toolbar_button_titled(
            ui,
            id,
            icon,
            (action.label(), text),
            action.pressed(),
            size,
        );
        emit(ui, &response, action, out);
        return response;
    }
    let lead = lead_of_icon(action, icon);
    let response = ui
        .add_enabled_ui(action.enabled(), |ui| {
            toolbar_button_lead(ui, id, lead, action.icon_tip(), action.pressed(), size)
        })
        .inner;
    emit(ui, &response, action, out);
    response
}

/// A menu row for `action`, with `shortcut` at its end; `check` makes it one of a choice, checked
/// when true. A click emits its commands.
pub fn action_menu_item(
    ui: &mut Ui,
    icon: Option<IconId>,
    action: &ActionVm,
    check: Option<bool>,
    shortcut: Option<&str>,
    out: &mut Intents,
) -> Response {
    let icon = icon.or(action.icon());
    let response = ui
        .add_enabled_ui(action.enabled(), |ui| match check {
            Some(checked) => super::menu::menu_choice(ui, icon, action.label(), checked, shortcut),
            None => super::menu::menu_entry(ui, icon, action.label(), shortcut),
        })
        .inner;
    emit(ui, &response, action, out);
    reason_tooltip(response, action, RectAlign::RIGHT)
}

/// `vm`'s select, named `id`, led by `lead`, at least `least` wide, showing the
/// option chosen: each option with its icon, an unavailable one disabled with its reason as its
/// tooltip; choosing another emits its commands. Disabled while no option is available, the shown
/// (else the first) option's reason as its tooltip. Its label is drawn by its caller (`field`,
/// `field_row`).
pub fn action_select(
    ui: &mut Ui,
    id: Id,
    lead: Option<IconId>,
    vm: &SelectFieldVm,
    least: f32,
    out: &mut Intents,
) -> Response {
    action_select_in(ui, id, lead, vm, least, false, out)
}

/// [`action_select`] whose labels' digits are in the numeric face when `numeric`
/// (`OptionSelect numeric`: steps, speeds, sizes).
pub fn action_select_in(
    ui: &mut Ui,
    id: Id,
    lead: Option<IconId>,
    vm: &SelectFieldVm,
    least: f32,
    numeric: bool,
    out: &mut Intents,
) -> Response {
    let shown = match vm.chosen() {
        Some(option) => super::select::Shown::Chosen(option.label()),
        None => super::select::Shown::Placeholder(vm.placeholder.as_deref().unwrap_or("")),
    };
    let availability = vm.availability();
    let response = ui
        .add_enabled_ui(availability.allowed, |ui| {
            let labels = vm.options.iter().map(|o| o.label()).chain(vm.placeholder.as_deref());
            super::select::select_trigger(ui, id, lead, shown, labels, least, numeric)
        })
        .inner;
    let response = match reason_of(&availability) {
        Some(reason) => tooltip(response, reason, RectAlign::TOP),
        None => response,
    };
    super::select::select_popup(&response, |ui| {
        for (i, option) in vm.options.iter().enumerate() {
            let checked = vm.selected == Some(i);
            let row = ui
                .add_enabled_ui(option.enabled(), |ui| {
                    super::menu::menu_choice_in(ui, option.icon(), option.label(), numeric, checked, None)
                })
                .inner;
            if row.clicked() && !checked {
                out.extend(option.commands().cloned());
            }
            if let Some(reason) = option.reason() {
                tooltip(row, reason, RectAlign::RIGHT);
            }
        }
    });
    response
}

/// A text button that sends what the view model builds from typed input (a target speed, an
/// override, a line for the console): enabled as `availability` says, its reason as the tooltip
/// when it is not, `tooltip` when it is. The caller pushes the command it builds on a click.
pub fn gated_button(
    ui: &mut Ui,
    label: &str,
    icon: Option<IconId>,
    availability: &Availability,
    style: (ButtonVariant, ButtonSize),
    tooltip_text: Option<&str>,
) -> Response {
    let (variant, size) = style;
    let lead = match availability.pending {
        true => Some(ButtonLead::Spinner),
        false => icon.map(ButtonLead::Icon),
    };
    let response =
        ui.add_enabled_ui(availability.allowed, |ui| button_lead(ui, label, lead, variant, size, 0.0)).inner;
    match reason_of(availability).or(tooltip_text) {
        Some(tip) => tooltip(response, tip, RectAlign::TOP),
        None => response,
    }
}

/// `add`'s controls, disabled while `availability` refuses them, its reason their tooltip.
pub fn gated_ui<R>(ui: &mut Ui, availability: &Availability, add: impl FnOnce(&mut Ui) -> R) -> R {
    let shown = ui.add_enabled_ui(availability.allowed, add);
    if let Some(reason) = reason_of(availability) {
        tooltip(shown.response, reason, RectAlign::TOP);
    }
    shown.inner
}

/// The badge variant a tone draws in; the button variant a tone's action draws in.
pub fn badge_variant(tone: Tone) -> BadgeVariant {
    match tone {
        Tone::Default => BadgeVariant::Default,
        Tone::Secondary => BadgeVariant::Secondary,
        Tone::Outline => BadgeVariant::Outline,
        Tone::Destructive => BadgeVariant::Destructive,
        Tone::Warning => BadgeVariant::Warning,
    }
}

/// A badge from its view model, its tooltip above it while hovered.
pub fn badge_vm(ui: &mut Ui, vm: &BadgeVm) -> Response {
    badge_vm_at(ui, vm, RectAlign::TOP)
}

/// [`badge_vm`] with its tooltip on the side `align` gives.
pub fn badge_vm_at(ui: &mut Ui, vm: &BadgeVm, align: RectAlign) -> Response {
    let lead = vm.lead.map(|lead| match lead {
        BadgeLeadVm::Icon(icon) => BadgeLead::Icon(icon),
        BadgeLeadVm::Spinner => BadgeLead::Spinner,
    });
    let response = badge_with(ui, &vm.label, badge_variant(vm.tone), lead);
    match &vm.tooltip {
        Some(tip) => super::tooltip(response, tip, align),
        None => response,
    }
}

/// Paints a count into `rect` (as `count_size` gives for its label).
pub fn paint_count_vm(ui: &Ui, rect: egui::Rect, vm: &BadgeVm) {
    super::badge::paint_count(ui, rect, &vm.label, badge_variant(vm.tone));
}

/// A job's status badge, led by its icon, or by a spinner while it is busy.
pub fn job_status(ui: &mut Ui, vm: &JobStatusVm) -> Response {
    let lead = match (vm.icon, vm.busy) {
        (Some(icon), _) => Some(BadgeLead::Icon(icon)),
        (None, true) => Some(BadgeLead::Spinner),
        (None, false) => None,
    };
    badge_with(ui, &vm.label, badge_variant(vm.tone), lead)
}

/// The switch's size.
pub const SWITCH: Vec2 = Vec2::new(space::S8, 18.4);

/// A switch (round, primary when on, input when off); `None` draws it off and
/// faded, as while its state is unknown; `mixed` draws its thumb in the middle (some on, some off).
pub fn switch_shape(ui: &mut Ui, on: Option<bool>, mixed: bool, label: &str) -> Response {
    let t = theme::tokens(ui.ctx());
    let (rect, response) = ui.allocate_exact_size(SWITCH, egui::Sense::click());
    let enabled = ui.is_enabled();
    let checked = on.unwrap_or(false);
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Switch, enabled, checked, label));
    let fill = match checked || mixed {
        true => t.primary,
        false => t.input,
    };
    // A disabled Ui is faded by egui (`disabled_alpha`); an unknown state fades it the same way.
    let fade = |c: egui::Color32| match on.is_some() || mixed || !enabled {
        true => c,
        false => c.gamma_multiply(theme::opacity::DISABLED),
    };
    ui.painter().rect_filled(rect, rect.height() / 2.0, fade(fill));
    let inset = 1.5;
    let r = rect.height() / 2.0 - inset;
    let x = match (mixed, checked) {
        (true, _) => rect.center().x,
        (false, true) => rect.right() - r - inset,
        (false, false) => rect.left() + r + inset,
    };
    let thumb = match (t.dark, checked || mixed) {
        (true, true) => t.primary_foreground,
        (true, false) => t.foreground,
        (false, _) => t.background,
    };
    ui.painter().circle_filled(egui::pos2(x, rect.center().y), r, fade(thumb));
    response
}

/// A toggle's switch; flipping it emits its action's commands.
pub fn switch(ui: &mut Ui, toggle: &ToggleVm, out: &mut Intents) -> Response {
    let action = &toggle.action;
    let response =
        ui.add_enabled_ui(action.enabled(), |ui| switch_shape(ui, toggle.on, false, &toggle.label)).inner;
    emit(ui, &response, action, out);
    reason_tooltip(response, action, RectAlign::TOP)
}

/// A toggle in a right-to-left row: its switch at the end, its label before it.
pub fn toggle_inline(ui: &mut Ui, toggle: &ToggleVm, out: &mut Intents) {
    let t = theme::tokens(ui.ctx());
    switch(ui, toggle, out);
    hint_label(ui, &toggle.label, theme::medium(theme::size::XS), t.foreground, toggle.hint.as_deref());
}

/// A row as tall as its label: the toggle's label, explained by its hint, at the
/// start and its switch at the end.
pub fn toggle_row(ui: &mut Ui, toggle: &ToggleVm, out: &mut Intents) -> Response {
    let t = theme::tokens(ui.ctx());
    let size = Vec2::new(ui.available_width(), line::ROW);
    ui.allocate_ui_with_layout(size, egui::Layout::left_to_right(egui::Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = space::S2;
        hint_label(ui, &toggle.label, theme::medium(theme::size::XS), t.foreground, toggle.hint.as_deref());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| switch(ui, toggle, out));
    })
    .response
}

/// `vm`'s toggles in `style`, the chosen one pressed, each with its icon, one
/// that is unavailable disabled; clicking another emits its commands.
pub fn action_toggle_group(ui: &mut Ui, vm: &ToggleGroupVm, style: ToggleGroupStyle, out: &mut Intents) {
    let selected = vm.options.iter().position(|option| option.selected);
    let items: Vec<Choice<'_, usize>> = vm
        .options
        .iter()
        .enumerate()
        .map(|(i, option)| {
            let item = Choice::new(i, option.action.label())
                .enabled(option.action.enabled())
                .tip(option.action.reason());
            match option.action.icon() {
                Some(icon) => item.icon(icon),
                None => item,
            }
        })
        .collect();
    let chosen = super::toggle_group::toggle_group(ui, selected, &items, style);
    if let Some(option) = chosen.filter(|i| Some(*i) != selected).and_then(|i| vm.options.get(i)) {
        out.extend(option.action.commands().cloned());
    }
}

/// `vm` as tabs named `id`, sharing the row's width when `fill`: the chosen one
/// active, an unavailable one disabled with its reason as its tooltip; clicking another, when it
/// is available, emits its commands.
pub fn action_tabs(ui: &mut Ui, id: Id, vm: &ToggleGroupVm, fill: bool, out: &mut Intents) {
    let items: Vec<Choice<'_, usize>> = vm
        .options
        .iter()
        .enumerate()
        .map(|(i, tab)| {
            Choice::new(i, tab.action.label()).enabled(tab.action.enabled()).tip(tab.action.reason())
        })
        .collect();
    let selected = vm.options.iter().position(|tab| tab.selected).unwrap_or(0);
    let chosen = super::tabs::tabs(ui, id, selected, &items, fill);
    let tab = chosen.filter(|i| *i != selected).and_then(|i| vm.options.get(i));
    if let Some(tab) = tab.filter(|tab| tab.action.enabled()) {
        out.extend(tab.action.commands().cloned());
    }
}

/// `toggle` as a menu's checkbox item: its label, checked while it is
/// on, `shortcut` at its end, disabled while its action is; a click emits its commands.
pub fn toggle_menu_item(
    ui: &mut Ui,
    toggle: &ToggleVm,
    shortcut: Option<&str>,
    out: &mut Intents,
) -> Response {
    let on = toggle.on == Some(true);
    let response = ui
        .add_enabled_ui(toggle.action.enabled(), |ui| {
            super::menu::menu_check_entry(ui, &toggle.label, on, shortcut)
        })
        .inner;
    emit(ui, &response, &toggle.action, out);
    reason_tooltip(response, &toggle.action, RectAlign::RIGHT)
}

/// `toggle` as a field a line high: its label (explained by its hint) at the row's start, its
/// checkbox at the row's end, the label taking the rest; a click emits its commands.
pub fn check_field(ui: &mut Ui, toggle: &ToggleVm, out: &mut Intents) {
    let checked = toggle.on.unwrap_or(false);
    let enabled = toggle.action.enabled();
    let control = super::Control::Fixed(theme::icon::LG);
    super::field_row_of(ui, line::ROW, &toggle.label, toggle.hint.as_deref(), control, |ui| {
        let clicked = gated_ui(ui, toggle.action.availability(), |ui| {
            let size = Vec2::splat(theme::icon::LG);
            let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
            response.widget_info(|| {
                egui::WidgetInfo::selected(egui::Role::CheckBox, enabled, checked, &toggle.label)
            });
            super::form::paint_checkbox(ui, rect, checked);
            enabled && response.clicked()
        });
        if clicked {
            out.extend(toggle.action.commands().cloned());
        }
    });
}

/// `vm` as a checklist: its label at the start, and in the control column each of its toggles as a
/// checkbox and its label, one under the other, named `id`; a click emits its commands.
pub fn check_list(ui: &mut Ui, id: Id, vm: &CheckListVm, out: &mut Intents) {
    ui.push_id(id, |ui| {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = space::S2;
            ui.scope(|ui| {
                ui.set_width(theme::width::LABEL_COLUMN);
                ui.set_min_height(line::ROW);
                super::field_label(ui, vm.label, None);
            });
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = space::S2;
                for toggle in &vm.items {
                    check_row(ui, toggle, out);
                }
            });
        });
    });
}

/// `toggle` as a checkbox and its label, explained by its hint,
/// where the has a checkbox in place of a switch: a click emits its commands.
pub fn check_row(ui: &mut Ui, toggle: &ToggleVm, out: &mut Intents) {
    let checked = toggle.on.unwrap_or(false);
    let enabled = toggle.action.enabled();
    let clicked = gated_ui(ui, toggle.action.availability(), |ui| {
        super::form::checkbox_row(ui, checked, &toggle.label, toggle.hint.as_deref(), enabled)
    });
    if clicked.is_some() {
        out.extend(toggle.action.commands().cloned());
    }
}

/// What opens an [`action_menu_button`]'s menu.
#[derive(Debug, Clone, Copy)]
pub enum MenuTrigger<'a> {
    /// A toolbar button showing the icon, pressed while the menu is open.
    Icon(IconId),
    /// A ghost button showing the text (a menu bar's menu), highlighted while the menu is open.
    Label(&'a str),
}

/// A button named `id` and the menu of `entries` it opens at `align` of it (`sideOffset={4}`),
/// `title` its tooltip (an icon) or its name for assistive technology. Entries emit their commands;
/// the outcome says if Rename was clicked.
pub fn action_menu_button(
    ui: &mut Ui,
    id: Id,
    trigger: MenuTrigger<'_>,
    title: &str,
    entries: &[MenuEntryVm],
    align: RectAlign,
    out: &mut Intents,
) -> super::MenuOutcome {
    let open = egui::Popup::is_id_open(ui.ctx(), id.with("popup"));
    let response = match trigger {
        MenuTrigger::Icon(icon) => super::toolbar_button(ui, id, icon, title, open),
        MenuTrigger::Label(text) => menu_label_button(ui, id, text, title, open),
    };
    super::menu_at(&response, align, super::menu::GAP, theme::width::MENU, |ui| {
        super::menu_entries(ui, entries, out)
    })
    .unwrap_or_default()
}

/// A ghost button with `text` (ghost, padded as a control is), highlighted while `open`.
fn menu_label_button(ui: &mut Ui, id: Id, text: &str, title: &str, open: bool) -> Response {
    let t = theme::tokens(ui.ctx());
    let galley = ui.painter().layout_no_wrap(text.to_owned(), theme::medium(theme::size::XS), t.foreground);
    let size = Vec2::new(galley.size().x + 2.0 * theme::ControlSize::Default.pad(), theme::CONTROL_HEIGHT);
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let response = ui.interact(rect, id, egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::MenuItem, true, title));
    if response.hovered() || open {
        ui.painter().rect_filled(rect, t.radius.md, t.ghost_hover());
    }
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, t.foreground);
    response
}

/// The frame of a toolbar (padded `space::S3`): `add` places its buttons.
pub fn toolbar_frame(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    egui::Frame::new().inner_margin(theme::pad(space::S3)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(space::S2);
            add(ui);
        });
    });
}

/// A disclosure named `id` (a ghost button with a chevron before `label`, down while `open`):
/// returns its response; the caller's view model flips `open` on a click.
pub fn disclosure(ui: &mut Ui, id: Id, label: &str, open: bool) -> Response {
    let icon = match open {
        true => IconId::ChevronDown,
        false => IconId::ChevronRight,
    };
    ui.push_id(id, |ui| {
        super::button::button_with(ui, label, Some(icon), ButtonVariant::Ghost, ButtonSize::Sm)
    })
    .inner
}
