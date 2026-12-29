//! The PCB dialog: Gerber and drill files dropped or chosen, or a KiCad board's,
//! become pending operations on the setup. And the PCB operation's tool chooser: a library tool, then whether to apply one of its cutting presets.

use egui::{Id, Ui};
use openspindle_present::{PcbToolRowVm, PcbToolVm, PcbVm};

use super::{body_scroll, footer, header, just_opened};
use crate::theme::space;
use crate::widgets::{self, ButtonVariant, action_button};
use crate::{Intents, ids};

/// Names the tool chooser's list, the tool picked for the preset step, and the preset chosen
/// (salted with the operation and the tool).
const TOOLS: &str = "pcb.tools";
const PICKED: &str = "pcb.picked";
const PRESET: &str = "pcb.preset";

pub fn show(ui: &mut Ui, vm: &PcbVm, out: &mut Intents) {
    header(ui, vm.title, None);
    if let Some(back) = &vm.back {
        action_button(ui, back, ButtonVariant::Ghost, out);
    }
    // The drop area, and why the files were not added (`space::S5` apart).
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = space::S5;
        let dropped = widgets::drop_zone(ui, vm.accepts_drop, vm.drop, &[&vm.choose, &vm.kicad], out);
        if !dropped.is_empty() {
            out.push(vm.drop_files(dropped));
        }
        if let Some(error) = &vm.error {
            widgets::error_text(ui, error);
        }
    });
}

// ---------------------------------------------------------------------------------------------
// The tool chooser

/// The chooser: the library's tools, then, for a tool with cutting presets, whether to apply one.
/// The tool picked stays in UI memory while it is open; each opening starts again.
pub fn show_tool(ui: &mut Ui, vm: &PcbToolVm, out: &mut Intents) {
    let picked_id = Id::unique(ids::DIALOG).with(PICKED);
    if just_opened(ui) {
        ui.data_mut(|d| d.remove::<String>(picked_id));
    }
    let picked = ui.data(|d| d.get_temp::<String>(picked_id));
    let tool = picked.and_then(|id| vm.tools.iter().find(|tool| tool.id == id));
    match tool {
        Some(tool) => preset_step(ui, vm, tool, out),
        None => tool_step(ui, vm, picked_id, out),
    }
}

/// The library's tools, the kinds the operation usually takes first, and Cancel. A tool without
/// presets is set at a click; one with presets asks for a preset next.
fn tool_step(ui: &mut Ui, vm: &PcbToolVm, picked_id: Id, out: &mut Intents) {
    header(ui, vm.title, None);
    if let Some(empty) = &vm.empty {
        widgets::empty_vm(ui, empty, out);
    }
    body_scroll(ui, Id::unique(ids::DIALOG).with(TOOLS), |ui| {
        ui.spacing_mut().item_spacing.y = space::S2;
        for tool in &vm.tools {
            // A tool with presets asks for one next; its card's action is None.
            let card = ui.push_id(&tool.id, |ui| widgets::tool_card_button(ui, &tool.card, out)).inner;
            if card.clicked() && tool.card.action.is_none() {
                ui.data_mut(|d| d.insert_temp(picked_id, tool.id.clone()));
            }
        }
    });
    footer(ui, &[&vm.cancel], ButtonVariant::Outline, out);
}

/// After a tool, whether to apply one of its cutting presets: the tool, the preset select (the
/// suggested one first chosen), Keep current values and Apply preset.
fn preset_step(ui: &mut Ui, vm: &PcbToolVm, tool: &PcbToolRowVm, out: &mut Intents) {
    let step = &vm.preset;
    header(ui, step.title, None);
    widgets::tool_card(ui, &vm.preset_card(tool), out);
    let chosen_id = Id::unique(ids::DIALOG).with(PRESET).with(&vm.operation.0).with(&tool.id);
    let mut chosen: Option<usize> = ui.data(|d| d.get_temp(chosen_id)).unwrap_or(tool.suggested);
    let options = vm.preset_options(tool);
    widgets::field_row(ui, step.label, Some(step.hint), widgets::Control::Fill, |ui| {
        let width = ui.available_width();
        if let Some(next) = widgets::select_sized(ui, chosen_id.with("select"), chosen, &options, width) {
            chosen = next;
        }
    });
    ui.data_mut(|d| d.insert_temp(chosen_id, chosen));
    let keep = vm.keep(tool);
    let apply = vm.apply(tool, chosen);
    footer(ui, &[&keep, &apply], ButtonVariant::Default, out);
}
