//! A select (the input's box with a chevron at its end); its popup is a menu of
//! [`super::menu::menu_choice`] rows, the chosen one checked. [`select_field`] draws a select from
//! its view model: options with icons or swatches, under headings, cleared by a ×, closed by a
//! footer entry.

use egui::{Id, Popup, Rect, RectAlign, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo};
use openspindle_ports::Finish;
use openspindle_present::{ActionVm, Availability, IconId, SelectFieldVm, reason_of};

use super::lucide::paint_lucide;
use super::material::paint_material_swatch;
use super::menu::{GAP, menu_choice_in, menu_choice_painted, menu_label, menu_separator, rows};
use super::tooltip;
use crate::theme::{self, CONTROL_HEIGHT, icon, space, stroke, width};
use crate::{Intents, ids};

/// [`select`] at least `width` points wide (the width of its room), the label at its start and the chevron at
/// its end.
pub fn select_sized<T: Copy + PartialEq>(
    ui: &mut Ui,
    id: Id,
    selected: T,
    options: &[(T, &str)],
    least: f32,
) -> Option<T> {
    select_with(ui, id, None, selected, options, least)
}

/// [`select_sized`] with `lead` before its label (a reference's kind, a material's swatch icon).
pub fn select_with<T: Copy + PartialEq>(
    ui: &mut Ui,
    id: Id,
    lead: Option<IconId>,
    selected: T,
    options: &[(T, &str)],
    least: f32,
) -> Option<T> {
    let label = options.iter().find(|(v, _)| *v == selected).map_or("", |(_, l)| *l);
    let response =
        select_trigger(ui, id, lead, Shown::Chosen(label), options.iter().map(|(_, l)| *l), least, false);
    let mut chosen = None;
    select_popup(&response, |ui| {
        for (value, text) in options {
            if super::menu::menu_choice(ui, None, text, *value == selected, None).clicked() {
                chosen = Some(*value);
            }
        }
    });
    chosen
}

/// What a select's trigger shows: the option chosen, or its placeholder, muted.
#[derive(Clone, Copy)]
pub(super) enum Shown<'a> {
    Chosen(&'a str),
    Placeholder(&'a str),
}

/// What stands before a trigger's label.
#[derive(Clone, Copy)]
pub(super) enum Lead<'a> {
    Icon(IconId),
    /// A material's swatch.
    Swatch(&'a Finish),
}

impl Lead<'_> {
    fn room(&self) -> f32 {
        match self {
            Self::Icon(_) => icon::MD + space::S1_5,
            Self::Swatch(_) => icon::LG + space::S1_5,
        }
    }
}

/// A select's trigger named `id`, showing `shown` led by `lead`, as wide as the
/// widest of `labels` and at least `least`, but no wider than the room `ui` has; its response opens
/// its popup ([`select_popup`]).
pub(super) fn select_trigger<'a>(
    ui: &mut Ui,
    id: Id,
    lead: Option<IconId>,
    shown: Shown<'_>,
    labels: impl Iterator<Item = &'a str>,
    least: f32,
    numeric: bool,
) -> egui::Response {
    trigger(ui, id, lead.map(Lead::Icon), shown, labels, least, numeric, None).0
}

/// [`select_trigger`] led by a [`Lead`], with `clear` (a ×, before the chevron) when the choice
/// may be cleared: the trigger, and whether the × was clicked.
#[allow(clippy::too_many_arguments)]
fn trigger<'a>(
    ui: &mut Ui,
    id: Id,
    lead: Option<Lead<'_>>,
    shown: Shown<'_>,
    labels: impl Iterator<Item = &'a str>,
    least: f32,
    numeric: bool,
    clear: Option<&ActionVm>,
) -> (egui::Response, bool) {
    let t = theme::tokens(ui.ctx());
    // A placeholder is muted.
    let (label, colour) = match shown {
        Shown::Chosen(label) => (label, t.foreground),
        Shown::Placeholder(label) => (label, t.muted_foreground),
    };
    let widest = labels
        .map(|l| super::text::control_label(ui, l, numeric, t.foreground, None).size().x)
        .fold(0.0_f32, f32::max);
    let pad = space::S2;
    let lead_room = lead.as_ref().map_or(0.0, Lead::room);
    let clear_room = match clear {
        Some(_) => icon::MD + space::S1_5,
        None => 0.0,
    };
    // The padding, the label, `space::S1_5`, the chevron; never wider than the room it has (at least
    // `least`), its label cut to fit.
    let fit = (pad + lead_room + widest + clear_room + space::S1_5 + icon::MD + pad).max(least);
    let size = Vec2::new(fit.min(ui.available_width().max(least)), CONTROL_HEIGHT);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let response = ui.interact(rect, Id::unique(ids::SELECT).with(id), Sense::click());
    let enabled = ui.is_enabled();
    response.widget_info(|| WidgetInfo::labeled(egui::Role::ComboBox, enabled, label));

    // The input's wash: more of it in the dark theme, and more again while hovered.
    let fill = match (t.dark, response.hovered()) {
        (true, true) => theme::over(t.background, t.input, 0.5),
        _ => t.field_fill(),
    };
    ui.painter().rect(rect, t.radius.md, fill, Stroke::new(stroke::BORDER, t.input), StrokeKind::Inside);
    let mut x = rect.left() + pad;
    match lead {
        Some(Lead::Icon(lead)) => {
            let at = Rect::from_center_size(
                egui::pos2(x + icon::MD / 2.0, rect.center().y),
                Vec2::splat(icon::MD),
            );
            paint_lucide(ui.painter(), at, lead, t.foreground);
        }
        Some(Lead::Swatch(finish)) => {
            let at = Rect::from_center_size(
                egui::pos2(x + icon::LG / 2.0, rect.center().y),
                Vec2::splat(icon::LG),
            );
            paint_material_swatch(ui.painter(), at, finish);
        }
        None => {}
    }
    x += lead_room;
    let chevron = Rect::from_center_size(
        egui::pos2(rect.right() - pad - icon::MD / 2.0, rect.center().y),
        Vec2::splat(icon::MD),
    );
    paint_lucide(ui.painter(), chevron, IconId::ChevronDown, t.muted_foreground);
    let mut end = chevron.left() - space::S1_5;
    let mut cleared = false;
    if let Some(clear) = clear {
        let at =
            Rect::from_center_size(egui::pos2(end - icon::MD / 2.0, rect.center().y), Vec2::splat(icon::MD));
        let cross = ui.interact(at, Id::unique(ids::SELECT).with(id).with("clear"), Sense::click());
        let tint = match cross.hovered() {
            true => t.foreground,
            false => t.muted_foreground,
        };
        paint_lucide(ui.painter(), at, IconId::X, tint);
        cleared = cross.clicked() && clear.enabled();
        tooltip(cross, clear.reason().unwrap_or(clear.label()), RectAlign::TOP);
        end = at.left() - space::S1_5;
    }
    let galley = super::text::control_label(ui, label, numeric, colour, Some((end - x).max(0.0)));
    ui.painter().galley(egui::pos2(x, rect.center().y - galley.size().y / 2.0), galley, colour);
    (response, cleared)
}

/// A select's popup under `trigger` (at least the trigger's width), its rows
/// drawn by `add_rows`.
pub(super) fn select_popup(trigger: &egui::Response, add_rows: impl FnOnce(&mut Ui)) {
    let popup_width = trigger.rect.width().max(width::MENU_MIN);
    Popup::menu(trigger).width(popup_width).gap(GAP).show(|ui| rows(ui, popup_width, add_rows));
}

/// How a select field is drawn beyond its view model.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SelectLook {
    /// Before the label of the option shown (a swatch leads instead where the options have one).
    pub lead: Option<IconId>,
    /// The least width of its trigger; the room of its row to fill it.
    pub least: f32,
    /// The digits of its labels in the numeric face (steps, speeds, sizes).
    pub numeric: bool,
}

/// An option of a select, borrowed from its view model.
pub(super) struct Choice<'a> {
    pub label: &'a str,
    pub icon: Option<IconId>,
    pub swatch: Option<&'a Finish>,
    pub chosen: bool,
    pub action: &'a ActionVm,
}

/// A run of options under a heading.
pub(super) struct Section<'a> {
    pub heading: Option<&'a str>,
    pub choices: Vec<Choice<'a>>,
}

/// Everything a select draws, borrowed from the view model it comes from.
pub(super) struct Spec<'a> {
    pub sections: Vec<Section<'a>>,
    pub placeholder: &'a str,
    pub clear: Option<&'a ActionVm>,
    pub footer: Option<&'a ActionVm>,
    pub availability: Availability,
}

impl<'a> Spec<'a> {
    fn of(vm: &'a SelectFieldVm) -> Self {
        let choice = |index: usize, action: &'a ActionVm| Choice {
            label: action.label(),
            icon: action.icon(),
            swatch: vm.swatch(index),
            chosen: vm.selected == Some(index),
            action,
        };
        let sections = match vm.groups.is_empty() {
            true => vec![Section {
                heading: None,
                choices: vm.options.iter().enumerate().map(|(i, a)| choice(i, a)).collect(),
            }],
            false => vm
                .groups
                .iter()
                .map(|group| Section {
                    heading: Some(group.label.as_str()),
                    choices: group
                        .options
                        .clone()
                        .filter_map(|i| vm.options.get(i).map(|a| choice(i, a)))
                        .collect(),
                })
                .collect(),
        };
        Self {
            sections,
            placeholder: vm.placeholder.as_deref().unwrap_or(""),
            clear: vm.clear.as_ref().filter(|_| vm.chosen().is_some()),
            footer: vm.footer.as_ref(),
            availability: vm.availability(),
        }
    }
}

/// `vm`'s select named `id`, showing the option chosen: each option with its icon
/// or swatch, under its heading, an unavailable one disabled with its reason as its tooltip;
/// choosing another emits its commands. The × in the trigger clears the choice while one is
/// chosen, and the footer entry follows the options past a separator. Disabled while no option is
/// available, the shown (else the first) option's reason as its tooltip. Its label is drawn by its
/// row ([`field_vm`](super::field_vm)).
pub fn select_field(
    ui: &mut Ui,
    id: Id,
    vm: &SelectFieldVm,
    look: SelectLook,
    out: &mut Intents,
) -> egui::Response {
    select_spec(ui, id, &Spec::of(vm), look, out)
}

/// Draws a select from `spec`.
pub(super) fn select_spec(
    ui: &mut Ui,
    id: Id,
    spec: &Spec<'_>,
    look: SelectLook,
    out: &mut Intents,
) -> egui::Response {
    let chosen = spec.sections.iter().flat_map(|s| &s.choices).find(|c| c.chosen);
    let shown = match chosen {
        Some(choice) => Shown::Chosen(choice.label),
        None => Shown::Placeholder(spec.placeholder),
    };
    let lead = match chosen.and_then(|c| c.swatch) {
        Some(finish) => Some(Lead::Swatch(finish)),
        None => look.lead.map(Lead::Icon),
    };
    let labels = spec.sections.iter().flat_map(|s| &s.choices).map(|c| c.label).chain(Some(spec.placeholder));
    let (response, cleared) = ui
        .add_enabled_ui(spec.availability.allowed, |ui| {
            trigger(ui, id, lead, shown, labels, look.least, look.numeric, spec.clear)
        })
        .inner;
    if cleared && let Some(clear) = spec.clear {
        out.extend(clear.commands().cloned());
    }
    let response = match reason_of(&spec.availability) {
        Some(reason) => tooltip(response, reason, RectAlign::TOP),
        None => response,
    };
    select_popup(&response, |ui| {
        for section in &spec.sections {
            if let Some(heading) = section.heading {
                menu_label(ui, heading);
            }
            for choice in &section.choices {
                let row = ui
                    .add_enabled_ui(choice.action.enabled(), |ui| match choice.swatch {
                        Some(finish) => {
                            let paint = |painter: &egui::Painter, rect: Rect| {
                                paint_material_swatch(painter, rect, finish);
                            };
                            menu_choice_painted(ui, &paint, choice.label, choice.chosen)
                        }
                        None => {
                            menu_choice_in(ui, choice.icon, choice.label, look.numeric, choice.chosen, None)
                        }
                    })
                    .inner;
                if row.clicked() && !choice.chosen {
                    out.extend(choice.action.commands().cloned());
                }
                if let Some(reason) = choice.action.reason() {
                    tooltip(row, reason, RectAlign::RIGHT);
                }
            }
        }
        if let Some(footer) = spec.footer {
            if spec.sections.iter().any(|s| !s.choices.is_empty()) {
                menu_separator(ui);
            }
            super::action_menu_item(ui, None, footer, None, None, out);
        }
    });
    response
}
