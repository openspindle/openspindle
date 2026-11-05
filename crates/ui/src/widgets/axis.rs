//! An axis as the UI shows it: its letter in its colour, X/Y/Z values in a
//! row (alone, or labelled as a reading), and number fields, one per axis, in a row or one to a
//! row.

use egui::text::{LayoutJob, TextFormat};
use std::sync::Arc;

use egui::{Align, Galley, Id, Layout, Response, RichText, Ui, Vec2};
use openspindle_ports::Axis;
use openspindle_present::{ActionVm, AxesFieldVm, NumberFieldVm, XyzRowVm, XyzVm};

use super::field::{Control, end_buttons, field_row};
use super::form::number_field;
use super::numeric::{append_job, numeric_text};
use crate::Intents;
use crate::theme::{self, line, space};

/// `axis`'s letter.
pub const fn axis_letter(axis: Axis) -> &'static str {
    match axis {
        Axis::X => "X",
        Axis::Y => "Y",
        Axis::Z => "Z",
    }
}

/// `axis`'s letter in its colour, medium at `size::XS`.
pub fn axis_label(ui: &mut Ui, axis: Axis) -> Response {
    let t = theme::tokens(ui.ctx());
    ui.label(RichText::new(axis_letter(axis)).font(theme::medium(theme::size::XS)).color(t.axis(axis)))
}

/// X, Y and Z as a value shows them, side by side: each axis' letter in its colour, then its
/// value in the numeric face, `space::S3` between the axes.
pub fn xyz_inline(ui: &mut Ui, xyz: &XyzVm) -> Response {
    let job = xyz_job(ui, xyz);
    ui.label(job)
}

/// [`xyz_inline`]'s text laid out, for a painter that places it (a tree row's value).
pub fn xyz_galley(ui: &Ui, xyz: &XyzVm) -> Arc<Galley> {
    ui.painter().layout_job(xyz_job(ui, xyz))
}

fn xyz_job(ui: &Ui, xyz: &XyzVm) -> LayoutJob {
    let t = theme::tokens(ui.ctx());
    let mut job = LayoutJob::default();
    for (n, (axis, value)) in xyz.axes().into_iter().enumerate() {
        let gap = match n {
            0 => 0.0,
            _ => space::S3,
        };
        let letter = TextFormat {
            font_id: theme::medium(theme::size::XS),
            color: t.axis(axis),
            valign: Align::Center,
            ..Default::default()
        };
        job.append(axis_letter(axis), gap, letter);
        append_job(&mut job, &numeric_text(value, theme::size::XS, t.foreground), space::S1);
    }
    job
}

/// A labelled X/Y/Z value as a reading row shows it (`line::ROW` high): its label muted at the
/// start, the value by axis at the end.
pub fn xyz_row(ui: &mut Ui, row: &XyzRowVm) -> Response {
    let t = theme::tokens(ui.ctx());
    let size = Vec2::new(ui.available_width(), line::ROW);
    ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |ui| {
        ui.set_height(line::ROW);
        ui.label(RichText::new(&row.label).font(theme::regular(theme::size::XS)).color(t.muted_foreground));
        // From the end, so the unit comes first.
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = space::S1;
            if let Some(unit) = &row.unit {
                ui.label(RichText::new(unit).font(theme::regular(theme::size::XS)).color(t.muted_foreground));
            }
            xyz_inline(ui, &row.value);
        });
    })
    .response
}

/// Number fields in a row sharing its width (the gap the Ui's item spacing
/// gives), each led by its axis' letter and ended by its unit, named `id` salted with its key;
/// each committed value pushes what its view model makes of it. Without a label: a row of a table
/// or of a card draws its own.
pub fn axes_inline(ui: &mut Ui, id: Id, fields: &[NumberFieldVm], out: &mut Intents) {
    let gap = ui.spacing().item_spacing.x;
    let count = fields.len().max(1) as f32;
    let width = (ui.available_width() - gap * (count - 1.0)) / count;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        for vm in fields {
            ui.allocate_ui(Vec2::new(width, theme::CONTROL_HEIGHT), |ui| {
                ui.set_width(width);
                number_field(ui, id.with(&vm.key), vm, out);
            });
        }
    });
}

/// How [`axes_field`] lays its fields out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AxesLayout {
    /// All in one row after the label (an anchor's X and Y).
    Row,
    /// One to a row, the label on the first (an offset, a rotation, a position).
    Rows,
}

/// `vm`'s number fields along axes as `layout` says, its label (explained by its hint) on the
/// first row, each field led by its axis' letter and ended by its unit, named `id` salted with its
/// key; each committed value pushes what its view model makes of it. `end`'s icon buttons follow
/// the first row's field, and the rows after it keep their room, so the fields line up.
pub fn axes_field(
    ui: &mut Ui,
    id: Id,
    vm: &AxesFieldVm,
    layout: AxesLayout,
    end: &[ActionVm],
    out: &mut Intents,
) {
    match layout {
        AxesLayout::Row => {
            field_row(ui, &vm.label, vm.hint.as_deref(), Control::Fill, |ui| {
                end_buttons(ui, end, out);
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    axes_inline(ui, id, &vm.fields, out);
                });
            });
        }
        AxesLayout::Rows => {
            let mut kept = 0.0;
            for (n, field) in vm.fields.iter().enumerate() {
                let (text, hint) = match n {
                    0 => (vm.label.as_str(), vm.hint.as_deref()),
                    _ => ("", None),
                };
                field_row(ui, text, hint, Control::Fill, |ui| {
                    match n {
                        0 => {
                            let room = ui.available_width();
                            end_buttons(ui, end, out);
                            kept = room - ui.available_width();
                        }
                        _ => ui.add_space(kept),
                    }
                    number_field(ui, id.with(&field.key), field, out);
                });
            }
        }
    }
}
