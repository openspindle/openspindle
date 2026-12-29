//! The probing strategies' pictures' scenes, made for the dialog that shows them: once per key,
//! on a blocking thread, never retried.

use super::*;
use crate::state::StrategyPictures;
use openspindle_ports::{StrategyPictureKey, StrategyScene};

impl Core {
    /// Requests the scenes the open Probing or Add operation dialog's strategy pictures need,
    /// each once.
    pub(super) fn strategy_pictures(&mut self) {
        self.flow_pictures();
        let plate = match &self.state.shell.dialog {
            Some(Dialog::Probing(plate) | Dialog::AddOperation(plate)) => plate,
            _ => return,
        };
        let outline = Arc::clone(&self.state.workspace.outline);
        let asked = &self.state.pictures.asked;
        if asked.as_ref().is_some_and(|(seen, id)| Arc::ptr_eq(seen, &outline) && id == plate) {
            return;
        }
        self.state.pictures.asked = Some((Arc::clone(&outline), plate.clone()));
        let Some(plate) = outline.setup(plate) else { return };
        for offer in &plate.probing.strategies {
            let Some(key) = StrategyPictures::key(&outline, plate, offer) else { continue };
            self.request_picture(key);
        }
    }

    /// The tiles' scenes while an interactive flow shows its Choose step, each once.
    fn flow_pictures(&mut self) {
        let Some(flow) = &self.state.prepare.flow else { return };
        if flow.step_kind() != Some(crate::state::StepKind::Choose) {
            return;
        }
        let keys: Vec<StrategyPictureKey> = flow
            .spec
            .choices
            .iter()
            .filter_map(|choice| choice.picture.clone())
            .filter(|key| !self.state.pictures.slots.contains_key(key))
            .collect();
        for key in keys {
            self.request_picture(key);
        }
    }

    /// Makes the key's scene on a blocking thread, unless it is made or being made.
    fn request_picture(&mut self, key: StrategyPictureKey) {
        if self.state.pictures.slots.contains_key(&key) {
            return;
        }
        self.state.pictures.slots.insert(key.clone(), Slot::Pending);
        let engine = self.services.workspace.clone();
        let doc = self.state.workspace.doc.clone();
        let inbox = self.inbox.clone();
        self.spawn(async move {
            let made = key.clone();
            let task = tokio::task::spawn_blocking(move || engine.strategy_scene(&doc, &made));
            let scene = task.await.unwrap_or_else(|error| {
                log::error!("making a strategy picture stopped: {error}");
                None
            });
            inbox.post(Event::Done(Box::new(move |core| core.strategy_picture_made(key, scene)))).await;
        });
    }

    fn strategy_picture_made(&mut self, key: StrategyPictureKey, scene: Option<StrategyScene>) {
        let slot = match scene {
            Some(scene) => Slot::Ready(Arc::new(scene)),
            None => {
                log::debug!("strategy {} on {} has no picture", key.strategy.as_str(), key.definition);
                Slot::Failed("The strategy has no picture.".to_owned())
            }
        };
        self.state.pictures.slots.insert(key, slot);
    }
}
