//! The NC source viewer: an operation's NC by section, as the setup's program has it.

use egui::{Id, Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2};
use openspindle_present::NcSourceVm;

use super::{footer, header};
use crate::theme::{self, stroke};
use crate::widgets::{self, ButtonVariant};
use crate::{Intents, ids};

/// Names the listing.
const VIEW: &str = "nc_source.view";
/// The listing's height, as a share of the window's.
const HEIGHT_SHARE: f32 = 0.5;

pub fn show(ui: &mut Ui, vm: &NcSourceVm, out: &mut Intents) {
    header(ui, &vm.title, None);
    let height = ui.ctx().content_rect().height() * HEIGHT_SHARE;
    match (&vm.listing, &vm.empty) {
        (Some(listing), _) => {
            // The operation's lines in a bordered box.
            let t = theme::tokens(ui.ctx());
            let (outer, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::hover());
            let line = Stroke::new(stroke::BORDER, t.border);
            ui.painter().rect_stroke(outer, t.radius.md, line, StrokeKind::Inside);
            let mut inner = ui.new_child(UiBuilder::new().max_rect(outer.shrink(stroke::BORDER)));
            widgets::code_listing(&mut inner, Id::unique(ids::DIALOG).with(VIEW), listing, out);
        }
        (None, Some(empty)) => {
            widgets::empty_vm(ui, empty, out);
        }
        (None, None) => {}
    }
    footer(ui, &[&vm.close], ButtonVariant::Default, out);
}
