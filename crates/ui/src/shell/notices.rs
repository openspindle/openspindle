//! The notices, stacked at the window's bottom right as toasts:
//! its level's icon (a spinner while work is under way), the message, its description and
//! its button. The newest is in front with up to two peeking out behind it; the pointer over the
//! stack spreads it out and holds every notice's time. A notice with an expiry dismisses itself
//! once it has shown that long; hovering one shows its close button at its top right corner, inside
//! the card, and its button dismisses it too.

use std::sync::Arc;

use egui::epaint::Shadow;
use egui::{
    Align2, Area, Color32, Context, CornerRadius, Galley, Id, Order, Pos2, Rect, Sense, Stroke, StrokeKind,
    Ui, UiBuilder, Vec2,
};
use openspindle_present::{IconId, NoticeVm};

use crate::theme::{ControlSize, icon, space, stroke};
use crate::widgets::{ButtonVariant, action_button_sized, action_icon_button, paint_lucide, paint_spinner};
use crate::{Intents, ids, theme};

/// The toast's width, its offset from the window's corner and the gap between spread-out toasts.
const WIDTH: f32 = theme::width::TOAST;
const OFFSET: f32 = space::S6;
const GAP: f32 = 14.0;
/// The padding of 16 pt; the icon (16 pt, pulled 3 pt into the padding) and the 6 pt gap after it.
const PAD: f32 = space::S4;
const ICON: f32 = icon::LG;
const ICON_PULL: f32 = 3.0;
const TEXT_LEFT: f32 = PAD - ICON_PULL + ICON + space::S1 + space::S1_5;
/// The button (24 pt tall, 8 pt at its sides, 12 pt text), 6 pt after the text.
const BUTTON: ControlSize = ControlSize::Sm;
const BUTTON_GAP: f32 = space::S1_5;
/// The title's and description's size and line height (small, relaxed text).
const TEXT: f32 = theme::size::XS;
const TITLE_LINE: f32 = theme::line::XS_RELAXED;
const DESCRIPTION_LINE: f32 = theme::line::XS_RELAXED;
/// How much of the title's colour the description's is (#3f3f3f light,
/// #e8e8e8 dark).
const DESCRIPTION_MIX: f32 = 0.85;
/// How many toasts show while the stack is gathered.
const VISIBLE: usize = 3;
/// Each one behind is this much narrower (by 5 % for each).
const SHRINK: f32 = 0.05;
/// The close button's size and how far it sits inside the toast's top right corner. The text
/// stops short of it, and a toast's button sits below it.
const BUTTON_CLOSE: ControlSize = ControlSize::Xs;
const CLOSE: f32 = BUTTON_CLOSE.height();
const CLOSE_INSET: f32 = space::S1;
const CLOSE_ROOM: f32 = CLOSE_INSET + CLOSE;

/// A toast laid out: its text and button, and its height.
struct Laid<'a> {
    notice: &'a NoticeVm,
    title: Arc<Galley>,
    description: Option<Arc<Galley>>,
    button: Option<Arc<Galley>>,
    height: f32,
}

pub fn show(ctx: &Context, notices: &[NoticeVm], out: &mut Intents) {
    if notices.is_empty() {
        return;
    }
    let area = Id::unique(ids::NOTICES);
    let spread_id = area.with("spread");
    let spread = ctx.data(|d| d.get_temp::<bool>(spread_id)).unwrap_or(false);
    let now = ctx.input(|i| i.time);
    Area::new(area).order(Order::Foreground).anchor(Align2::RIGHT_BOTTOM, Vec2::new(-OFFSET, -OFFSET)).show(
        ctx,
        |ui| {
            let laid: Vec<Laid<'_>> = notices.iter().rev().map(|notice| lay_out(ui, notice)).collect();
            let front = laid.first().map_or(0.0, |l| l.height);
            let height = match spread {
                true => laid.iter().map(|l| l.height).sum::<f32>() + GAP * (laid.len() as f32 - 1.0),
                false => front,
            };
            let (whole, _) = ui.allocate_exact_size(Vec2::new(WIDTH, height), Sense::hover());
            let mut covered = whole;
            match spread {
                // Newest at the bottom, each older one above it.
                true => {
                    let mut bottom = whole.bottom();
                    for toast in &laid {
                        let rect = Rect::from_min_max(
                            Pos2::new(whole.left(), bottom - toast.height),
                            Pos2::new(whole.right(), bottom),
                        );
                        paint(ui, toast, rect, out);
                        bottom = rect.top() - GAP;
                    }
                }
                // The older ones peek out above the newest, narrower each, their contents hidden.
                false => {
                    for (index, _) in laid.iter().enumerate().take(VISIBLE).skip(1).rev() {
                        let inset = WIDTH * SHRINK * index as f32 / 2.0;
                        let rect = Rect::from_min_max(
                            Pos2::new(whole.left() + inset, whole.top() - GAP * index as f32),
                            Pos2::new(whole.right() - inset, whole.bottom() - GAP * index as f32),
                        );
                        card(ui, rect);
                        covered = covered.union(rect);
                    }
                    if let Some(toast) = laid.first() {
                        paint(ui, toast, whole, out);
                    }
                }
            }
            let hovered = ui.rect_contains_pointer(covered.expand(stroke::BORDER));
            if hovered != spread {
                ui.data_mut(|d| d.insert_temp(spread_id, hovered));
                ui.ctx().request_repaint();
            }
            for notice in notices {
                if let Some(after) = notice.expires_after {
                    expire(ui, area.with(notice.id), now, after.as_secs_f64(), hovered, notice, out);
                }
            }
        },
    );
}

/// The toast's text and button at the toast's width, and how tall that makes it.
fn lay_out<'a>(ui: &Ui, notice: &'a NoticeVm) -> Laid<'a> {
    let t = theme::tokens(ui.ctx());
    let button = notice.action.as_ref().map(|action| {
        ui.painter().layout_no_wrap(
            action.label().to_owned(),
            theme::medium(theme::size::XS),
            Color32::PLACEHOLDER,
        )
    });
    let button_width = button.as_ref().map_or(0.0, |galley| button_size(galley).x + BUTTON_GAP);
    let wrap = WIDTH - TEXT_LEFT - CLOSE_ROOM - button_width;
    let title = text(ui, &notice.message, theme::medium(TEXT), t.popover_foreground, wrap, TITLE_LINE);
    let description = notice.description.as_ref().map(|description| {
        text(ui, description, theme::regular(TEXT), description_colour(&t), wrap, DESCRIPTION_LINE)
    });
    let content = title.size().y + description.as_ref().map_or(0.0, |galley| galley.size().y);
    let height = match button {
        Some(_) => (2.0 * PAD + content.max(ICON)).max(CLOSE_ROOM + space::S1 + BUTTON.height() + PAD),
        None => 2.0 * PAD + content.max(ICON),
    };
    Laid { notice, title, description, button, height }
}

/// The button's size for its label.
fn button_size(label: &Galley) -> Vec2 {
    Vec2::new(label.size().x + 2.0 * BUTTON.pad(), BUTTON.height())
}

fn text(ui: &Ui, text: &str, font: egui::FontId, colour: Color32, wrap: f32, line: f32) -> Arc<Galley> {
    let mut job = egui::text::LayoutJob::single_section(
        text.to_owned(),
        egui::TextFormat { font_id: font, color: colour, line_height: Some(line), ..Default::default() },
    );
    job.wrap.max_width = wrap;
    ui.painter().layout_job(job)
}

/// The description's colour (#3f3f3f light, #e8e8e8 dark), just short of the title's.
fn description_colour(t: &theme::Tokens) -> Color32 {
    theme::over(t.popover, t.popover_foreground, DESCRIPTION_MIX)
}

/// The toast's card: the popover's ground, border, corner radius and shadow.
fn card(ui: &Ui, rect: Rect) {
    let t = theme::tokens(ui.ctx());
    let radius = CornerRadius::same(t.radius.lg);
    let shadow: Shadow = ui.style().visuals.popup_shadow;
    ui.painter().add(shadow.as_shape(rect, radius));
    ui.painter().rect(rect, radius, t.popover, Stroke::new(stroke::BORDER, t.border), StrokeKind::Inside);
}

fn paint(ui: &mut Ui, toast: &Laid<'_>, rect: Rect, out: &mut Intents) {
    let t = theme::tokens(ui.ctx());
    let notice = toast.notice;
    let id = Id::unique(ids::NOTICES).with(notice.id);
    let response = ui.interact(rect, id, Sense::hover());
    card(ui, rect);
    // The icon beside the title's first line.
    let icon = Rect::from_center_size(
        Pos2::new(rect.left() + PAD - ICON_PULL + ICON / 2.0, rect.top() + PAD + TITLE_LINE / 2.0),
        Vec2::splat(ICON),
    );
    match notice.loading {
        true => paint_spinner(ui, icon, t.popover_foreground),
        false => paint_lucide(ui.painter(), icon, notice.severity.notice_icon(), t.popover_foreground),
    }
    let mut y = rect.top() + PAD;
    let x = rect.left() + TEXT_LEFT;
    ui.painter().galley(Pos2::new(x, y), toast.title.clone(), t.popover_foreground);
    y += toast.title.size().y;
    if let Some(description) = &toast.description {
        ui.painter().galley(Pos2::new(x, y), description.clone(), description_colour(&t));
    }
    if let (Some(action), Some(label)) = (&notice.action, &toast.button) {
        let size = button_size(label);
        let at =
            Rect::from_min_size(Pos2::new(rect.right() - PAD - size.x, rect.bottom() - PAD - size.y), size);
        let mut place = ui.new_child(UiBuilder::new().id_salt(id.with("action")).max_rect(at));
        action_button_sized(&mut place, action, ButtonVariant::Default, BUTTON, size.x, out);
    }
    // The close button at the top right corner, inside the card, while the pointer is over the toast.
    if response.contains_pointer() && notice.dismiss.enabled() {
        let at = Rect::from_min_size(
            Pos2::new(rect.right() - CLOSE_ROOM, rect.top() + CLOSE_INSET),
            Vec2::splat(CLOSE),
        );
        let mut place = ui.new_child(UiBuilder::new().id_salt(id.with("close")).max_rect(at));
        action_icon_button(&mut place, IconId::X, &notice.dismiss, ButtonVariant::Ghost, BUTTON_CLOSE, out);
    }
}

/// Counts down `notice`'s time on show (standing still while `held`) and dismisses it once it is
/// up; asks for a repaint when it will be.
fn expire(ui: &Ui, id: Id, now: f64, after: f64, held: bool, notice: &NoticeVm, out: &mut Intents) {
    let key = id.with("expiry");
    // What is left, and when it was last counted.
    let (left, last) = ui.data(|d| d.get_temp::<(f64, f64)>(key)).unwrap_or((after, now));
    let left = match held {
        true => left,
        false => left - (now - last).max(0.0),
    };
    ui.data_mut(|d| d.insert_temp(key, (left, now)));
    if left <= 0.0 {
        if notice.dismiss.enabled() {
            out.extend(notice.dismiss.commands().cloned());
        }
        return;
    }
    if !held {
        ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(left));
    }
}
