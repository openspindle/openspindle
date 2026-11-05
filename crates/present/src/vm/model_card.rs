//! A model's card (`widgets::model_card`, `widgets::model_tile_with`): its picture, name and
//! details, and what can be done with it. The Models dialog and Home's tiles (models, projects,
//! Autodesk Fusion documents) show their entries with it.

use openspindle_ports::ModelRef;

use super::ActionVm;
use crate::icon::IconId;
use crate::image::ImageVm;

/// A model, project or document as a card.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelCardVm {
    /// The model it shows; None without one.
    pub model: Option<ModelRef>,
    /// The model's name.
    pub name: String,
    /// What the model is: what it is for and its size ("Fixture · 70 × 2.4 × 57 mm").
    pub details: Option<String>,
    pub picture: ModelPictureVm,
    /// Its row actions, each with an icon: shown while the card is hovered and in its right-click
    /// menu, after `open`.
    pub actions: Vec<ActionVm>,
    /// What choosing the card itself does; first in its right-click menu.
    pub open: Option<ActionVm>,
}

impl ModelCardVm {
    /// Whether the card as a control can be chosen now; a card without an `open` action always
    /// shows as it is.
    pub fn enabled(&self) -> bool {
        self.open.as_ref().is_none_or(ActionVm::enabled)
    }
}

/// A model's picture.
#[derive(Clone, Debug, PartialEq)]
pub enum ModelPictureVm {
    /// None: the icon on a muted ground (no model, a picture that could not be drawn).
    Icon(IconId),
    /// Being found or drawn: the muted ground meanwhile.
    Waiting,
    /// The model drawn in the light theme, and in the dark theme when it has one of its own.
    Ready { light: ImageVm, dark: Option<ImageVm> },
}
