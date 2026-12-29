//! Machine definitions: what a machine's machine definition offers (its image, anchors and probing strategies), as the outline
//! reads them. Vendor data comes from the machine definition through the adapter, never from generic code.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::tool_numbers::ToolNumbersOutline;

/// One of a machine definition's own anchors.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DefinitionAnchor {
    pub id: String,
    pub name: String,
}

/// A machine's machine definition, as the adapter describes it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MachineDefinitionOutline {
    pub id: String,
    /// The machine model it is for, as the firmware adapter names it.
    pub model: String,
    /// Every device model it is for, as devices announce them; a device's machine definition is the one whose
    /// list holds its model exactly.
    #[serde(default)]
    pub device_models: Vec<String>,
    pub name: String,
    /// The id of its machine's model in the Models library, which a copy of names the machine definition by
    /// (`composition::Model::definition`).
    #[serde(default)]
    pub machine_model: String,
    /// The product picture, an asset key (`images/…`), when it has one.
    pub image: Option<String>,
    /// The port its machines listen on unless told otherwise.
    pub default_port: Option<u16>,
    pub anchors: Vec<DefinitionAnchor>,
    /// The tool numbers its machine selects its tools by.
    pub tool_numbers: ToolNumbersOutline,
    /// What its firmware does with its anchors, for Save as anchor; None to say nothing.
    #[serde(default)]
    pub anchor_notes: Option<AnchorNotes>,
    /// The codes of its machine's NC (the G-code glossary), in the glossary's group order.
    #[serde(default)]
    pub glossary: Arc<[GlossaryEntryOutline]>,
    /// The name of the simulator of its machine the app brings ("Z1 Simulator"); None for none.
    #[serde(default)]
    pub simulator: Option<String>,
    /// What jogging its machine offers.
    #[serde(default)]
    pub jog: DefinitionJogOutline,
    /// How far apart two work offsets may be and still be the same, mm, as its firmware compares
    /// them.
    #[serde(default)]
    pub work_offset_tolerance: f64,
    /// The stream sizes its machine's camera takes, smallest first; empty without a camera.
    #[serde(default)]
    pub camera_pictures: Vec<crate::PictureSize>,
}

/// The steps a machine's jog card offers, mm, and its speeds, shares of the axes' maximum rate,
/// each with the one it starts with.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DefinitionJogOutline {
    pub steps: Vec<f64>,
    pub step: f64,
    pub speeds: Vec<f64>,
    pub speed: f64,
}

/// What a machine definition's firmware does when its anchors move, as Save as anchor says it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AnchorNotes {
    /// What moving the first anchor changes; `{first}` stands for its name.
    pub first_moved: String,
    /// The hint of moving the others with the first.
    pub follow_hint: String,
}

/// A code of a machine definition's NC as the G-code glossary lists it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GlossaryEntryOutline {
    /// As programs write it: "G38.2", "M851", or a word's letter.
    pub code: String,
    pub name: String,
    pub description: String,
    /// The words it takes, space separated ("X Y Z F"); empty for none.
    pub words: String,
    /// One block that uses it.
    pub example: String,
    /// Its group's heading ("Motion", "Probing", …).
    pub group: String,
    pub machine: GlossarySupport,
    /// Why operations that use it do not combine into one program; None when they do.
    pub refusal: Option<String>,
}

/// What the machine definition's machine does with a code.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum GlossarySupport {
    #[default]
    Runs,
    /// It accepts it and does nothing with it.
    Ignored,
    Unsupported,
}
