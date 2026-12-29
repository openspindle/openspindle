//! Tokens → egui's style: the look of the app for egui's own widgets, with the sizes of the
//! small scale (controls 28 pt high, text 12 pt).

use egui::style::{Selection, WidgetVisuals};
use egui::{Color32, CornerRadius, Stroke, Style, TextStyle, Vec2, Visuals};

use super::fonts::{self, size};
use super::metrics::{CONTROL_HEIGHT, duration, icon, opacity, pad, space, stroke};
use super::tokens::Tokens;

pub fn style(t: &Tokens) -> Style {
    let mut style = Style { visuals: visuals(t), ..Style::default() };
    style.text_styles = [
        (TextStyle::Small, fonts::regular(size::XXS)),
        (TextStyle::Body, fonts::regular(size::XS)),
        (TextStyle::Button, fonts::medium(size::XS)),
        (TextStyle::Heading, fonts::medium(size::SM)),
        (TextStyle::Monospace, fonts::mono(size::XS)),
    ]
    .into();
    let s = &mut style.spacing;
    s.item_spacing = Vec2::new(space::S2, space::S1_5);
    s.button_padding = Vec2::new(space::S2, space::S1);
    s.interact_size = Vec2::new(CONTROL_HEIGHT, CONTROL_HEIGHT);
    s.menu_margin = pad(space::S1);
    s.window_margin = pad(space::S4);
    // A scroll bar's handle is drawn in the widgets' fill, not in the text colour.
    s.scroll.foreground_color = false;
    s.icon_width = icon::MD;
    s.icon_width_inner = space::S2;
    style.interaction.tooltip_delay = duration::TOOLTIP;
    // Text is not selectable, as in the app: a label never takes a click from its row.
    style.interaction.selectable_labels = false;
    style
}

fn visuals(t: &Tokens) -> Visuals {
    let base = match t.dark {
        true => Visuals::dark(),
        false => Visuals::light(),
    };
    let md = CornerRadius::same(t.radius.md);
    let lg = CornerRadius::same(t.radius.lg);
    let ring = Stroke::new(stroke::BORDER, t.ring());
    let field = t.field_fill();
    let widget = |bg: Color32, weak: Color32, stroke: Stroke, fg: Color32| WidgetVisuals {
        bg_fill: bg,
        weak_bg_fill: weak,
        bg_stroke: stroke,
        corner_radius: md,
        fg_stroke: Stroke::new(stroke::BORDER, fg),
        expansion: 0.0,
    };
    let border = Stroke::new(stroke::BORDER, t.border);
    let input = Stroke::new(stroke::BORDER, t.input);
    // `secondary` buttons, which egui's buttons are closest to.
    let secondary_hover = t.secondary_hover();
    Visuals {
        dark_mode: t.dark,
        override_text_color: None,
        weak_text_color: Some(t.muted_foreground),
        widgets: egui::style::Widgets {
            noninteractive: widget(t.card, t.card, border, t.foreground),
            inactive: widget(field, t.secondary, input, t.secondary_foreground),
            hovered: widget(field, secondary_hover, input, t.foreground),
            active: widget(t.muted, t.muted, Stroke::new(stroke::BORDER, t.ring), t.foreground),
            open: widget(t.muted, t.muted, input, t.foreground),
        },
        selection: Selection {
            bg_fill: t.primary.gamma_multiply(0.3),
            stroke: Stroke::new(stroke::BORDER, t.primary),
        },
        hyperlink_color: t.primary,
        faint_bg_color: t.muted,
        extreme_bg_color: field,
        text_edit_bg_color: Some(field),
        code_bg_color: t.muted,
        warn_fg_color: t.warning,
        error_fg_color: t.destructive,
        window_corner_radius: lg,
        window_shadow: t.shadow_md,
        window_fill: t.popover,
        window_stroke: ring,
        menu_corner_radius: lg,
        panel_fill: t.background,
        popup_shadow: t.shadow_md,
        // egui fades a disabled Ui by this; widgets never fade themselves again.
        disabled_alpha: opacity::DISABLED,
        text_cursor: egui::style::TextCursorStyle {
            stroke: Stroke::new(stroke::BORDER, t.foreground),
            ..base.text_cursor.clone()
        },
        ..base
    }
}
