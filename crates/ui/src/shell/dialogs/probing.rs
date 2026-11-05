//! The probing strategy picker: the strategies
//! Probing offers the setup, each a tile with its picture, name and what it does. A click selects
//! a tile; the footer's Start Interactive starts its flow without adding an operation, and Add to
//! setup adds its operation and selects it. Add operation shows the same picker, with "All
//! sources" before it ([`picker`]).

use egui::{Id, Ui};
use openspindle_present::{IconId, ProbingVm, TileVm};

use super::{body_scroll, footer, header, just_opened};
use crate::theme::space;
use crate::widgets::{self, ButtonSize, ButtonVariant};
use crate::{Intents, ids};

/// The strategies' grid: the most columns, and the least a tile is wide.
const COLUMNS: usize = 3;
const TILE_MIN: f32 = 180.0;
/// Names the picker's body and the selected strategy's id.
const BODY: &str = "probing.body";
const CHOSEN: &str = "probing.chosen";

pub fn show(ui: &mut Ui, vm: &ProbingVm, out: &mut Intents) {
    picker(ui, vm, None, out);
}

/// The picker; with `back`, its "Back" button first. Whether back was clicked.
pub(super) fn picker(ui: &mut Ui, vm: &ProbingVm, back: Option<&str>, out: &mut Intents) -> bool {
    header(ui, vm.title, None);
    let chosen_id = Id::unique(ids::DIALOG).with(CHOSEN);
    if just_opened(ui) {
        ui.data_mut(|d| d.remove::<String>(chosen_id));
    }
    let kept = ui
        .data(|d| d.get_temp::<String>(chosen_id))
        .filter(|id| vm.strategies.iter().any(|strategy| strategy.id == *id && selectable(strategy)));
    let mut chosen = kept.or_else(|| vm.strategies.iter().find(|s| selectable(s)).map(|s| s.id.clone()));
    let mut went_back = false;
    body_scroll(ui, Id::unique(ids::DIALOG).with(BODY), |ui| {
        ui.spacing_mut().item_spacing.y = space::S4;
        if let Some(back) = back {
            let (variant, size) = (ButtonVariant::Ghost, ButtonSize::Default);
            went_back = widgets::button_with(ui, back, Some(IconId::ArrowLeft), variant, size).clicked();
        }
        if let Some(reason) = &vm.unavailable
            && vm.strategies.is_empty()
        {
            widgets::muted(ui, reason);
            return;
        }
        widgets::field_set(ui, vm.legend, None, |ui| {
            widgets::tile_grid(ui, TILE_MIN, COLUMNS, &vm.strategies, |ui, strategy, width| {
                let selected = chosen.as_deref() == Some(strategy.id.as_str());
                if widgets::kept_tile(ui, width, strategy, selected, out) {
                    chosen = Some(strategy.id.clone());
                }
            });
        });
    });
    // The selected tile's buttons; disabled ones of the first while none can be selected.
    let selected = chosen
        .as_ref()
        .and_then(|id| vm.strategies.iter().find(|strategy| strategy.id == *id))
        .or_else(|| vm.strategies.first());
    let mut done = went_back;
    if let Some(strategy) = selected {
        let before = out.len();
        let actions: Vec<_> = strategy.actions.iter().collect();
        footer(ui, &actions, ButtonVariant::Default, out);
        done |= out.len() > before;
    }
    ui.data_mut(|d| match (chosen, done) {
        (Some(id), false) => {
            d.insert_temp(chosen_id, id);
        }
        // Forgotten as the dialog closes or goes back.
        _ => {
            d.remove::<String>(chosen_id);
        }
    });
    went_back
}

/// Whether a strategy's tile can be selected: Probing offers it for the setup.
fn selectable(strategy: &TileVm) -> bool {
    strategy.choice.action.enabled()
}
