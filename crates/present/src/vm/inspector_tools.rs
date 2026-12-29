//! A tool card's view model, the one shape every tool card is drawn from: an
//! operation's and a setup's tools, the PCB importer and its tool chooser, the Device Tool card
//! and the tool change.

use super::{ActionVm, ToolPictureVm};

/// A tool as its card shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolCardVm {
    /// The tool's name, or what the card offers without one ("Select Tool").
    pub name: String,
    /// "Ø 1.000 mm · 2 Flutes", "Touch Probe"; empty when unknown.
    pub details: String,
    /// "T1".
    pub slot: Option<String>,
    /// The tool drawn from its dimensions; a wrench without them.
    pub picture: Option<ToolPictureVm>,
    /// What clicking the card emits; None for a card that only shows its tool.
    pub action: Option<ActionVm>,
    /// What marks it before the slot: "Recommended".
    pub badge: Option<String>,
    /// The tool in use among those offered, checked at the card's end.
    pub selected: bool,
}
