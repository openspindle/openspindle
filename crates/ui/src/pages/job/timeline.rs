//! The job timeline (P26): the bar under the Job view, its title and
//! step, Back to live, the playback speed, the start, play and end buttons, the slider over the
//! program's steps with its ticks, and the share shown.

use egui::{Align, Frame, Id, Layout, Panel, Rect, RectAlign, Sense, Stroke, Ui, Vec2};
use openspindle_present::{IconId, ScrubberVm, TimelineVm};

use crate::theme::{self, ControlSize, space, stroke};
use crate::widgets::{self, ButtonVariant};
use crate::{Intents, ids};

/// The slider's thumb diameter.
const THUMB: f32 = theme::icon::SM;
/// A tick's size.
const TICK: Vec2 = Vec2::new(space::S1_5, space::S2);
/// The share's least width, so the slider keeps its length as the share grows.
const PERCENT_MIN: f32 = 36.0;

/// Claims a strip at the bottom of `ui` and draws the timeline in it; returns where the strip is, for what sits above it.
pub fn show(ui: &mut Ui, vm: &TimelineVm, out: &mut Intents) -> Rect {
    let t = theme::tokens(ui.ctx());
    Panel::bottom(Id::unique(ids::PREVIEW_SEEK).with("bar"))
        .resizable(false)
        .frame(Frame::new().fill(t.background))
        .show(ui, |ui| {
            widgets::separator(ui);
            Frame::new().inner_margin(theme::pad_xy(space::S4, space::S3)).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = space::S2;
                header(ui, vm, out);
                controls(ui, vm, out);
            });
        })
        .response
        .rect
}

/// The title, the step on show and Back to live.
fn header(ui: &mut Ui, vm: &TimelineVm, out: &mut Intents) {
    widgets::section_header(ui, &vm.header, out);
}

/// Start, play or pause, the slider, end, and the share shown.
fn controls(ui: &mut Ui, vm: &TimelineVm, out: &mut Intents) {
    let t = theme::tokens(ui.ctx());
    ui.horizontal(|ui| {
        let icon = |ui: &mut Ui, icon, action, out: &mut Intents| {
            widgets::action_icon_button(ui, icon, action, ButtonVariant::Ghost, ControlSize::Sm, out);
        };
        icon(ui, IconId::SkipBack, &vm.start, out);
        let play = match vm.playing {
            true => IconId::Pause,
            false => IconId::Play,
        };
        icon(ui, play, &vm.toggle, out);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            // The speed beside its label, at the end.
            let id = Id::unique(ids::PREVIEW_SEEK).with("speed");
            widgets::action_select_in(ui, id, None, &vm.speed, 0.0, true, out);
            widgets::field_label(ui, &vm.speed.label, vm.speed.hint.as_deref());
            let percent = widgets::numeric_text(&vm.percent, theme::size::XS, t.muted_foreground);
            let galley = ui.fonts_mut(|fonts| fonts.layout_job(percent));
            let (rect, _) = ui.allocate_exact_size(
                Vec2::new(galley.size().x.max(PERCENT_MIN), galley.size().y),
                Sense::hover(),
            );
            let at = egui::pos2(rect.right() - galley.size().x, rect.top());
            ui.painter().galley(at, galley, t.muted_foreground);
            icon(ui, IconId::SkipForward, &vm.end, out);
            slider(ui, &vm.scrubber, out);
        });
    });
}

/// The slider over the program's steps (`Slider`, max the step count), with a tick under it at
/// each mark; pressing or dragging seeks to the nearest step, a tick to its own. Disabled, it
/// is faded by egui.
fn slider(ui: &mut Ui, vm: &ScrubberVm, out: &mut Intents) {
    let allowed = vm.availability.allowed;
    ui.add_enabled_ui(allowed, |ui| {
        let t = theme::tokens(ui.ctx());
        let count = vm.count();
        // pt-1 pb-3: the track, then room for the ticks.
        let (rect, _) = ui.allocate_exact_size(
            Vec2::new(ui.available_width(), space::S1 + THUMB + space::S3),
            Sense::hover(),
        );
        let track_y = rect.top() + space::S1 + THUMB / 2.0;
        let track = Rect::from_x_y_ranges(
            rect.left() + THUMB / 2.0..=rect.right() - THUMB / 2.0,
            track_y - widgets::TRACK / 2.0..=track_y + widgets::TRACK / 2.0,
        );
        let x_of = |step: u32| match count {
            0 => track.left(),
            count => track.left() + track.width() * step as f32 / count as f32,
        };
        let hit = Rect::from_x_y_ranges(rect.x_range(), rect.top()..=track_y + THUMB / 2.0);
        let response = ui.interact(hit, Id::unique(ids::PREVIEW_SEEK), Sense::click_and_drag());
        let fraction = match count {
            0 => 0.0,
            count => vm.cursor.min(count) as f32 / count as f32,
        };
        widgets::paint_progress(ui, track, fraction, t.primary);
        let thumb = egui::pos2(x_of(vm.cursor.min(count)), track_y);
        // White in either theme.
        let white = match t.dark {
            true => t.foreground,
            false => t.background,
        };
        ui.painter().circle(thumb, THUMB / 2.0, white, Stroke::new(stroke::BORDER, t.ring));
        if (response.dragged() || response.clicked())
            && let Some(pointer) = response.interact_pointer_pos()
        {
            let share = ((pointer.x - track.left()) / track.width().max(1.0)).clamp(0.0, 1.0);
            let step = (share * count as f32).round() as u32;
            if step != vm.cursor {
                out.push(vm.seek(step));
            }
        }
        if let Some(reason) = openspindle_present::reason_of(&vm.availability) {
            widgets::tooltip(response, reason, RectAlign::TOP);
        }
        // The ticks, at the bottom, each its own button (outline for
        // an operation's start, secondary for an event).
        let tick_y = rect.bottom() - TICK.y / 2.0;
        for tick in &vm.steps.ticks {
            let centre = egui::pos2(x_of(tick.step), tick_y);
            let tick_rect = Rect::from_center_size(centre, TICK);
            let id = Id::unique(ids::PREVIEW_SEEK).with(("tick", tick.step, tick.line));
            let response = ui.interact(tick_rect, id, Sense::click());
            let fill = match (tick.operation, response.hovered()) {
                (true, true) => t.muted,
                (true, false) => t.background,
                (false, true) => t.secondary_hover(),
                (false, false) => t.secondary,
            };
            let border = match tick.operation {
                true => Stroke::new(stroke::BORDER, t.border),
                false => Stroke::NONE,
            };
            ui.painter().rect(tick_rect, t.radius.sm, fill, border, egui::StrokeKind::Inside);
            if response.clicked() {
                out.push(vm.seek(tick.step));
            }
            widgets::tooltip(response, &tick.title, RectAlign::TOP);
        }
    });
}
