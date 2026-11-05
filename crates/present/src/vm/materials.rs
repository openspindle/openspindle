//! Materials as a model's panel and the Material editor show them: the Material field, a select
//! of the Materials library's and the model's own materials, each with its swatch; and the
//! Material editor, both lists beside the fields of the material shown. Every field keeps the
//! material again with that field changed: in the library (`MaterialCmd::Put`), or in its
//! model (`ModelEdit::PutMaterial`).

use openspindle_app::{Command, MaterialCmd};
use openspindle_ports::Finish;
use openspindle_ports::composition::{Material, ModelEdit};

use super::{ActionVm, EmptyVm, NumberFieldVm, TextFieldVm, TreeVm};

/// The Material editor of a model: the library's and the model's own materials, and the fields
/// of the one shown.
#[derive(Clone, Debug, PartialEq)]
pub struct MaterialsDialogVm {
    /// "Materials".
    pub title: &'static str,
    /// The groups "This Model" and "Materials Library", each with Add Material at its end; a
    /// material's Remove is on its hover and, with Copy to Model or Copy to Library, in its
    /// right-click menu.
    pub tree: TreeVm,
    /// The material shown; None before one is chosen in a list.
    pub editor: Option<MaterialEditorVm>,
    /// What the editor shows with no material chosen.
    pub empty: EmptyVm,
    pub close: ActionVm,
}

/// The fields of the material shown, each keeping it again with that field changed.
#[derive(Clone, Debug, PartialEq)]
pub struct MaterialEditorVm {
    /// What its controls are kept by.
    pub key: String,
    /// Its name, the editor's title.
    pub title: String,
    pub swatch: Finish,
    pub name: TextFieldVm,
    /// "Colour".
    pub color: TextFieldVm,
    pub metallic: NumberFieldVm,
    pub roughness: NumberFieldVm,
    pub opacity: NumberFieldVm,
    pub clearcoat: NumberFieldVm,
    pub clearcoat_roughness: NumberFieldVm,
    /// "Emission".
    pub emission: TextFieldVm,
}

/// Where a material is kept: the Materials library, or a model of its own.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum MaterialPlace {
    Library,
    /// The model of that id.
    Model(String),
}

impl MaterialPlace {
    /// What keeping `material` here emits: the library's put, or the model kept with it in place
    /// of its material of that id, or added.
    pub(crate) fn keep(&self, material: Material) -> Command {
        match self {
            Self::Library => Command::Material(MaterialCmd::Put(Box::new(material))),
            Self::Model(model) => super::model_edit(model, ModelEdit::PutMaterial { material }),
        }
    }
}

/// Which field of a material a text or number field changes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum MaterialField {
    Name,
    Color,
    Metallic,
    Roughness,
    Opacity,
    Clearcoat,
    ClearcoatRoughness,
    Emission,
}

/// Where a material's text or number field goes: the material kept again with its field changed.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct MaterialFieldTarget {
    pub(crate) place: MaterialPlace,
    pub(crate) material: Box<Material>,
    pub(crate) field: MaterialField,
}

impl MaterialFieldTarget {
    /// The material with the text `text` in its field; None for a number's field, an empty
    /// name or a colour that is not one.
    pub(crate) fn text(&self, text: &str) -> Option<Command> {
        let mut material = self.material.as_ref().clone();
        match self.field {
            MaterialField::Name if text.trim().is_empty() => return None,
            MaterialField::Name => material.name = text.trim().to_owned(),
            MaterialField::Color => material.color = super::hex_colour(text)?,
            MaterialField::Emission => material.emission = super::hex_colour(text)?,
            _ => return None,
        }
        Some(self.place.keep(material))
    }

    /// The material with the number `value` in its field; None for a text's field.
    pub(crate) fn number(&self, value: f64) -> Option<Command> {
        let mut material = self.material.as_ref().clone();
        let value = value.clamp(0.0, 1.0);
        match self.field {
            MaterialField::Metallic => material.metallic = value,
            MaterialField::Roughness => material.roughness = value,
            MaterialField::Opacity => material.opacity = value,
            MaterialField::Clearcoat => material.clearcoat = value,
            MaterialField::ClearcoatRoughness => material.clearcoat_roughness = value,
            _ => return None,
        }
        Some(self.place.keep(material))
    }
}
