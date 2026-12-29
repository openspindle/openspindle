//! An interactive flow's step panel (I3): a card at the bottom right of the Prepare view, below
//! the view cube and clear of the viewer's toolbar, with the picking hint centred left of it, so
//! the 3D view stays in sight and in reach. It shows the step (the Device Tool card; the tiles; the Device
//! Coordinates and Jog cards with Pick; the parameters; the summary and Run), then Back and Next
//! at its foot. A picked point's confirm stands at its left, or over it where the view leaves no
//! room there.

use egui::{Align, Align2, Area, Id, Layout, Order, Rect, Ui, Vec2, pos2};
use openspindle_app::ViewportId;
use openspindle_present::{FlowOutcomeVm, FlowPanelVm, FlowRunVm, FlowStepVm, FlowVm, PickedVm, TileVm};

use crate::pages::device::{coordinates, jog, tool};
use crate::theme::{CONTROL_HEIGHT, OVERLAY_INSET, space};
use crate::viewport;
use crate::widgets::{self, ButtonSize, ButtonVariant, CardSize, Control, PANEL_PADDING, action_button};
use crate::{Intents, ids, theme};

/// The panel's width, the least where three Coordinates tiles fit side by side with their Machine
/// rows (Space Grotesk and Space Mono) inside an inspector panel's padding.
pub const WIDTH: f32 = 440.0;
/// The room it leaves the viewer's toolbar and the cube, and between its items.
const GAP: f32 = space::S3;
/// The foot's padding: the panel's at its sides and foot, the body's own above it.
const FOOT_MARGIN: egui::Margin = theme::pad_edges(PANEL_PADDING, PANEL_PADDING, 0.0, PANEL_PADDING);
/// The space Back and Next take at the foot, with its padding under them.
const FOOT: f32 = CONTROL_HEIGHT + PANEL_PADDING;
/// The tiles: two to a row, each at least this wide.
const TILE_COLUMNS: usize = 2;
const TILE_WIDTH: f32 = 120.0;
/// The picked point's confirm.
const CONFIRM_WIDTH: f32 = 256.0;

/// The panel over `view` (the rect of the view `viewport`, below the bar), from its bottom right up to below the
/// cube, and the confirm at its left. Its left edge stays clear of the viewer's toolbar (its eye
/// at the bottom), the cube moves clear of it should it come down, and the picking hint centres
/// left of it, so it stays where it is when Pick starts. Without room at its left for the
/// confirm, the confirm stands at the top of its column and the panel below it.
pub fn show(ui: &mut Ui, viewport: ViewportId, view: Rect, vm: &FlowVm, out: &mut Intents) {
    let id = Id::unique(ids::FLOW_PANEL).with(vm.id);
    let ctx = ui.ctx().clone();
    let left = viewport::toolbar_rect(&ctx, viewport, view).right() + GAP;
    let x = (view.right() - OVERLAY_INSET - WIDTH).max(left);
    let top = viewport::cube_home(view).bottom() + GAP;
    let bottom = (view.bottom() - OVERLAY_INSET).max(top);
    let picked = match &vm.panel.step {
        FlowStepVm::Position { picked: Some(picked), .. } => Some(picked),
        _ => None,
    };
    let beside = x - left >= CONFIRM_WIDTH + GAP;
    let mut panel_top = top;
    if let Some(picked) = picked.filter(|_| !beside) {
        let area = Rect::from_min_max(pos2(x, top), pos2(x + CONFIRM_WIDTH, bottom));
        let shown = confirm(ui, id.with("confirm"), area, Align2::LEFT_TOP, picked, out);
        panel_top = (shown.bottom() + GAP).min(bottom);
    }
    let area = Rect::from_min_max(pos2(x, panel_top), pos2(x + WIDTH, bottom));
    let rect = panel(ui, id, area, vm, out);
    viewport::keep_clear_of_cube(&ctx, viewport, rect);
    viewport::reserve_right(&ctx, viewport, rect);
    if let Some(picked) = picked.filter(|_| beside) {
        let at = pos2(rect.left() - GAP - CONFIRM_WIDTH, top);
        let area = Rect::from_min_max(at, pos2(at.x + CONFIRM_WIDTH, rect.bottom()));
        confirm(ui, id.with("confirm"), area, Align2::LEFT_BOTTOM, picked, out);
    }
}

/// A layer of the panel's own over the view, at `area`'s corner `pivot` names: above the view's
/// picking marks and hint, so they and clicks stay under it (its own popups and tooltips open
/// above it).
fn over_view(id: Id, area: Rect, pivot: Align2) -> Area {
    Area::new(id).order(Order::Foreground).pivot(pivot).fixed_pos(pivot.pos_in_rect(&area)).constrain(false)
}

/// The panel in `area`, as tall as it needs up to the area's height; returns where it is.
fn panel(ui: &mut Ui, id: Id, area: Rect, vm: &FlowVm, out: &mut Intents) -> Rect {
    let t = theme::tokens(ui.ctx());
    // The panel pads its own body and foot, as the inspector's panels do.
    let frame = widgets::overlay_frame(&t, 0.0);
    let room = widgets::frame_room(&frame);
    let inner = WIDTH - room.x;
    // While the run goes there is neither Back nor Next.
    let has_foot = vm.panel.back.is_some() || vm.panel.next.is_some();
    let foot_room = match has_foot {
        true => FOOT,
        false => 0.0,
    };
    let body = (area.height() - room.y - foot_room).max(0.0);
    let shown = over_view(id, area, Align2::LEFT_BOTTOM).show(ui.ctx(), |ui| {
        ui.set_max_size(area.size());
        frame.show(ui, |ui| {
            ui.set_width(inner);
            ui.set_max_width(inner);
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.allocate_ui_with_layout(Vec2::new(inner, body), Layout::top_down(Align::Min), |ui| {
                widgets::inspector_panel(ui, id.with("scroll"), &vm.panel.title, GAP, |ui| {
                    // Sized to its contents, as the Device page's columns are, so rows aligned to
                    // their ends don't reach down the whole scroll area.
                    let width = ui.available_width();
                    ui.allocate_ui_with_layout(Vec2::new(width, 0.0), Layout::top_down(Align::Min), |ui| {
                        ui.set_width(width);
                        ui.spacing_mut().item_spacing.y = GAP;
                        if let Some(description) = vm.panel.description {
                            widgets::muted_relaxed(ui, description);
                        }
                        step(ui, id, &vm.panel.step, out);
                    });
                });
            });
            if has_foot {
                egui::Frame::new().inner_margin(FOOT_MARGIN).show(ui, |ui| foot(ui, &vm.panel, out));
            }
        })
    });
    shown.response.rect
}

/// Back at the start, Next (or Run, or Done) at the end.
fn foot(ui: &mut Ui, vm: &FlowPanelVm, out: &mut Intents) {
    let size = Vec2::new(ui.available_width(), CONTROL_HEIGHT);
    ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |ui| {
        if let Some(back) = &vm.back {
            action_button(ui, back, ButtonVariant::Outline, out);
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if let Some(next) = &vm.next {
                action_button(ui, next, ButtonVariant::Default, out);
            }
        });
    });
}

fn step(ui: &mut Ui, id: Id, vm: &FlowStepVm, out: &mut Intents) {
    match vm {
        FlowStepVm::Tool(selection) => tool::selection(ui, selection, out),
        FlowStepVm::Choose { tiles, datum } => {
            choose(ui, tiles, out);
            if let Some(datum) = datum {
                widgets::field_vm(ui, id.with("datum"), datum, Control::Fill, out);
            }
        }
        FlowStepVm::Position { start, coordinates: card, jog: pad, .. } => {
            if let Some(start) = start {
                widgets::reading(ui, start);
            }
            ui.scope(|ui| coordinates::body_in_a_row(ui, card, out));
            widgets::separator(ui);
            ui.scope(|ui| jog::body(ui, pad, out));
        }
        FlowStepVm::Parameters(rows) => {
            for (n, row) in rows.iter().enumerate() {
                widgets::field_vm(ui, id.with("param").with(n), row, Control::Fill, out);
            }
        }
        FlowStepVm::Run(run) => run_step(ui, id, run, out),
    }
}

/// The tiles, two to a row.
fn choose(ui: &mut Ui, tiles: &[TileVm], out: &mut Intents) {
    widgets::tile_grid(ui, TILE_WIDTH, TILE_COLUMNS, tiles, |ui, tile, width| {
        widgets::choice_tile(ui, width, tile, out);
    });
}

// ---------------------------------------------------------------------------------------------
// Run

fn run_step(ui: &mut Ui, id: Id, vm: &FlowRunVm, out: &mut Intents) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = space::S1;
        for row in &vm.summary {
            widgets::reading(ui, row);
        }
    });
    widgets::field_group(ui, id.with("run"), &vm.fields, Control::Fill, out);
    if let Some(progress) = &vm.progress {
        widgets::busy(ui, progress);
    }
    match &vm.outcome {
        Some(FlowOutcomeVm::Found { header, coordinates, restored, rows }) => {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = space::S1;
                widgets::card_header(ui, header, out);
                for row in coordinates {
                    widgets::xyz_row(ui, row);
                }
                for row in rows {
                    widgets::reading(ui, row);
                }
                match restored {
                    Some(Ok(kept)) => {
                        widgets::muted(ui, kept);
                    }
                    Some(Err(reason)) => {
                        widgets::error_text(ui, reason);
                    }
                    None => {}
                }
            });
        }
        Some(FlowOutcomeVm::Failed(alert)) => {
            widgets::alert_vm(ui, alert, out);
        }
        None => {}
    }
}

// ---------------------------------------------------------------------------------------------
// The picked point's confirm

/// The confirm in `area`, at its corner `pivot` names: where the point is, the height above it,
/// and Move XY, Move XYZ and Cancel, each a click. Returns where it is.
fn confirm(ui: &mut Ui, id: Id, area: Rect, pivot: Align2, vm: &PickedVm, out: &mut Intents) -> Rect {
    widgets::overlay_card(ui.ctx(), over_view(id, area, pivot), CardSize::Small, Some(CONFIRM_WIDTH), |ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = space::S1;
            widgets::card_title(ui, vm.title);
            for row in &vm.rows {
                widgets::xyz_row(ui, row);
            }
        });
        // The height stays as typed (UI memory) for Move XYZ.
        let height = &vm.height;
        let mut typed = None;
        widgets::field_row(ui, &height.label, height.hint.as_deref(), Control::Fill, |ui| {
            typed = Some(widgets::number_entry(ui, id.with("height"), height));
        });
        let submitted = typed.as_ref().is_some_and(|typed| typed.submitted);
        let height = height.take(typed.and_then(|typed| typed.value));
        ui.horizontal(|ui| {
            action_button(ui, &vm.move_xy, ButtonVariant::Outline, out);
            let style = (ButtonVariant::Default, ButtonSize::Default);
            widgets::submit_button(ui, &vm.move_xyz, &height, style, submitted, out);
        });
        action_button(ui, &vm.cancel, ButtonVariant::Ghost, out);
    })
}
