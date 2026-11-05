//! Files dropped on the window: projects open, with the
//! unsaved-changes check; NC and other files go through the import. While files are dragged
//! over the window it says what it takes. With a dialog open it takes nothing.

use egui::{Area, Context, Id, Order, Sense, Vec2};
use openspindle_present::{AppView, DropVm};

use crate::theme::width;
use crate::widgets;
use crate::{Intents, ids, theme};

/// The background colour at 80 % over the window.
const BACKDROP: f32 = 0.8;
/// The box the empty state is centred in.
const MIDDLE: Vec2 = Vec2::new(width::EMPTY_MAX, 160.0);

pub fn show(ctx: &Context, view: &AppView, out: &mut Intents) {
    if view.dialog.is_some() {
        return;
    }
    let target = &view.shell.drop;
    let (hovered, dropped) = ctx.input(|input| {
        let dropped: Vec<_> = input.raw.dropped_files.iter().map(|file| file.path().to_path_buf()).collect();
        (!input.raw.hovered_files.is_empty(), dropped)
    });
    if !dropped.is_empty() {
        out.push(target.command(dropped));
    }
    if hovered {
        overlay(ctx, target, out);
    }
}

/// The backdrop over the window, with what can be dropped in its middle.
fn overlay(ctx: &Context, vm: &DropVm, out: &mut Intents) {
    let t = theme::tokens(ctx);
    let screen = ctx.content_rect();
    Area::new(Id::unique(ids::DROP)).order(Order::Foreground).fixed_pos(screen.min).interactable(false).show(
        ctx,
        |ui| {
            ui.painter().rect_filled(screen, 0, t.background.gamma_multiply(BACKDROP));
            let (rect, _) = ui.allocate_exact_size(screen.size(), Sense::hover());
            let middle = egui::Rect::from_center_size(rect.center(), MIDDLE);
            ui.scope_builder(egui::UiBuilder::new().max_rect(middle), |ui| {
                widgets::empty_vm(ui, &vm.empty, out);
            });
        },
    );
}
