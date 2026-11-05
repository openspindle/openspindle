//! The probing strategies' pictures: each key's scene, made once off the UI thread and kept while
//! the app runs.

use std::collections::HashMap;
use std::sync::Arc;

use openspindle_ports::{Outline, ProbingOffer, SetupId, SetupOutline, StrategyPictureKey, StrategyScene};

use super::Slot;

#[derive(Debug, Default)]
pub struct StrategyPictures {
    /// Pending while it is made; Failed when there is none, which shows the strategy's icon.
    pub slots: HashMap<StrategyPictureKey, Slot<Arc<StrategyScene>>>,
    /// The outline and setup the keys were last asked for: until either changes, there are no
    /// new ones.
    pub asked: Option<(Arc<Outline>, SetupId)>,
}

impl StrategyPictures {
    /// The key's scene once it is made.
    pub fn scene(&self, key: &StrategyPictureKey) -> Option<&Arc<StrategyScene>> {
        self.slots.get(key).and_then(Slot::ready)
    }

    /// The picture Probing shows for an offer on the setup: its strategy on the setup's machine definition,
    /// probing with the probe it is offered with, at that probe's diameter. None without a machine definition
    /// or a probe.
    pub fn key(outline: &Outline, plate: &SetupOutline, offer: &ProbingOffer) -> Option<StrategyPictureKey> {
        let tool = offer.tool.as_ref()?;
        let diameter = outline.tools.iter().find(|candidate| &candidate.id == tool)?.diameter;
        Some(StrategyPictureKey {
            definition: plate.definition.clone()?,
            strategy: offer.id,
            tool: tool.clone(),
            diameter_um: diameter
                .filter(|value| value.is_finite())
                .map(|value| (value * 1000.0).round() as i64),
            variant: None,
        })
    }
}
