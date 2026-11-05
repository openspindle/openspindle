//! A toggle group (items medium at `size::XS`, pressed muted, the outline variant bordered), one
//! item pressed at a time, and the [`Choice`] its items and the tabs are made of.

use std::sync::Arc;

use egui::{Color32, FontId, Galley, Rect, Response, Role, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo};
use openspindle_present::IconId;

use super::lucide::paint_lucide_with;
use crate::theme::{self, ControlSize, Tokens, icon, space, stroke};

/// One item of a toggle group or a tab list: the value it stands for, its label, and optionally
/// a leading icon, whether it can be chosen and its tooltip (why
/// it cannot be).
#[derive(Debug, Clone, Copy)]
pub struct Choice<'a, T> {
    pub value: T,
    pub label: &'a str,
    pub icon: Option<IconId>,
    pub enabled: bool,
    pub tip: Option<&'a str>,
}

impl<'a, T> Choice<'a, T> {
    pub fn new(value: T, label: &'a str) -> Self {
        Self { value, label, icon: None, enabled: true, tip: None }
    }

    pub fn icon(mut self, icon: IconId) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub fn tip(mut self, tip: Option<&'a str>) -> Self {
        self.tip = tip;
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ToggleVariant {
    /// No fill.
    #[default]
    Default,
    /// The input's border.
    Outline,
}

/// How a toggle group looks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ToggleGroupStyle {
    pub variant: ToggleVariant,
    /// Labels in the mono face, as numbers to pick from are.
    pub mono: bool,
    /// The gap between items in points.
    pub spacing: f32,
    /// The items share the row's width equally.
    pub fill: bool,
}

impl Default for ToggleGroupStyle {
    fn default() -> Self {
        Self { variant: ToggleVariant::Default, mono: false, spacing: space::S2, fill: false }
    }
}

impl ToggleGroupStyle {
    pub fn outline() -> Self {
        Self { variant: ToggleVariant::Outline, ..Self::default() }
    }

    pub fn mono(mut self, mono: bool) -> Self {
        self.mono = mono;
        self
    }

    pub fn fill(mut self, fill: bool) -> Self {
        self.fill = fill;
        self
    }
}

/// How a choice lays out its content: its icon's size and stroke, and the gap between its icon
/// and its label.
#[derive(Debug, Clone, Copy)]
pub(super) struct ChoiceLook {
    pub icon: f32,
    pub stroke: f32,
    pub gap: f32,
}

/// The width of `item`'s content (its icon, label and badge, `look.gap` apart) in `font`, and its
/// label laid out.
pub(super) fn choice_content<T>(
    ui: &Ui,
    item: &Choice<'_, T>,
    font: FontId,
    look: ChoiceLook,
) -> (f32, Arc<Galley>) {
    let galley = ui.painter().layout_no_wrap(item.label.to_owned(), font, Color32::PLACEHOLDER);
    let icon = match (item.icon, item.label.is_empty()) {
        (Some(_), true) => look.icon,
        (Some(_), false) => look.icon + look.gap,
        (None, _) => 0.0,
    };
    (icon + galley.size().x, galley)
}

/// Paints `item`'s content (`content` wide, as [`choice_content`] measured it) centred in `rect`,
/// in `colour`.
pub(super) fn paint_choice<T>(
    ui: &Ui,
    rect: Rect,
    item: &Choice<'_, T>,
    galley: Arc<Galley>,
    content: f32,
    colour: Color32,
    look: ChoiceLook,
) {
    let mut x = rect.center().x - content / 2.0;
    if let Some(icon) = item.icon {
        let at =
            Rect::from_center_size(egui::pos2(x + look.icon / 2.0, rect.center().y), Vec2::splat(look.icon));
        paint_lucide_with(ui.painter(), at, icon, colour, look.stroke, 0.0);
        x += look.icon + look.gap;
    }
    ui.painter().galley(egui::pos2(x, rect.center().y - galley.size().y / 2.0), galley, colour);
}

/// The width each of `count` items gets sharing `available` points, `gap` apart.
pub(super) fn share(available: f32, count: usize, gap: f32) -> f32 {
    let count = count.max(1) as f32;
    (available - gap * (count - 1.0)) / count
}

/// A row of toggles, `selected` pressed; returns the value of the one clicked this frame.
pub fn toggle_group<T: Copy + PartialEq>(
    ui: &mut Ui,
    selected: Option<T>,
    items: &[Choice<'_, T>],
    style: ToggleGroupStyle,
) -> Option<T> {
    let mut chosen = None;
    let width = share(ui.available_width(), items.len(), style.spacing);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = style.spacing;
        for item in items {
            let width = match style.fill {
                true => Some(width),
                false => None,
            };
            let pressed = selected == Some(item.value);
            let response =
                ui.add_enabled_ui(item.enabled, |ui| toggle(ui, item, pressed, style, width)).inner;
            if response.clicked() {
                chosen = Some(item.value);
            }
            if let Some(tip) = item.tip {
                super::tooltip(response, tip, egui::RectAlign::TOP);
            }
        }
    });
    chosen
}

/// How wide a group of toggles labelled `labels` (no icons) is at their natural widths, for a
/// row that decides whether they fit.
pub fn toggle_group_width<'a>(
    ui: &Ui,
    labels: impl IntoIterator<Item = &'a str>,
    style: ToggleGroupStyle,
) -> f32 {
    let control = ControlSize::Default;
    let (height, pad) = (control.height(), control.pad());
    let font = match style.mono {
        true => theme::mono(ControlSize::Default.text()),
        false => theme::medium(ControlSize::Default.text()),
    };
    let widths: Vec<f32> = labels
        .into_iter()
        .map(|label| {
            let galley = ui.painter().layout_no_wrap(label.to_owned(), font.clone(), Color32::PLACEHOLDER);
            (galley.size().x + 2.0 * pad).max(height)
        })
        .collect();
    widths.iter().sum::<f32>() + style.spacing * widths.len().saturating_sub(1) as f32
}

/// One toggle (`Toggle`), `width` wide or as wide as its content.
pub fn toggle<T>(
    ui: &mut Ui,
    item: &Choice<'_, T>,
    pressed: bool,
    style: ToggleGroupStyle,
    width: Option<f32>,
) -> Response {
    let t = theme::tokens(ui.ctx());
    let size = ControlSize::Default;
    let font = match style.mono {
        true => theme::mono(ControlSize::Default.text()),
        false => theme::medium(ControlSize::Default.text()),
    };
    // `space::S1` between the icon and the label.
    let look = ChoiceLook { icon: icon::LG, stroke: size.icon_stroke(), gap: space::S1 };
    let (content, galley) = choice_content(ui, item, font, look);
    // Less padding before an icon.
    let start = match item.icon.is_some() && !item.label.is_empty() {
        true => size.pad_icon(),
        false => size.pad(),
    };
    let natural = (start + content + size.pad()).max(size.height());
    let (rect, response) = ui.allocate_exact_size(
        Vec2::new(width.unwrap_or(natural).max(size.height()), size.height()),
        Sense::click(),
    );
    let enabled = ui.is_enabled();
    response.widget_info(|| WidgetInfo::selected(Role::Button, enabled, pressed, item.label));
    let (fill, border, colour) = colours(&t, style.variant, pressed, response.hovered());
    ui.painter().rect(rect, t.radius.md, fill, Stroke::new(stroke::BORDER, border), StrokeKind::Inside);
    // The content where its padding puts it: centred in its own width, shifted by the lead's padding.
    let at = rect.translate(Vec2::new((start - size.pad()) / 2.0, 0.0));
    paint_choice(ui, at, item, galley, content, colour, look);
    response
}

/// Fill, border and text: muted while hovered or pressed, the outline's border the input's.
fn colours(t: &Tokens, variant: ToggleVariant, pressed: bool, hovered: bool) -> (Color32, Color32, Color32) {
    let fill = match pressed || hovered {
        true => t.muted,
        false => Color32::TRANSPARENT,
    };
    let border = match variant {
        ToggleVariant::Outline => t.input,
        ToggleVariant::Default => Color32::TRANSPARENT,
    };
    (fill, border, t.foreground)
}
