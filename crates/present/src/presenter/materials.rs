//! A model's materials: its panel's Material field, a select of the Materials library's and the
//! model's own materials, and the Material editor it opens. Library materials are kept on this
//! computer and shared by every model; a model's own go with the model. Either list copies a
//! material into the other. Removing a library material asks first.

use openspindle_app::{AppState, Command, Dialog, MaterialCmd, ShellCmd};
use openspindle_ports::Finish;
use openspindle_ports::composition::{
    Material, MaterialLibrary, MaterialRef, Model, ModelEdit, NodePath, new_material_id,
};

use super::design_inspector::{COPY_FIRST, Editor};
use super::{action, close, shell};
use crate::icon::IconId;
use crate::vm::{
    ActionVm, ConfirmVm, EmptyVm, MaterialEditorVm, MaterialField, MaterialFieldTarget, MaterialPlace,
    MaterialsDialogVm, MenuEntryVm, ModelPlace, NumberFieldVm, NumberTarget, RowId, SelectFieldVm,
    SelectGroupVm, SelectVm, TextFieldVm, TextTarget, TreeActionVm, TreeGroupVm, TreeItemVm, TreeNodeVm,
    TreeVm, model_edit,
};

/// The label of a model's own materials, in the select and in the editor.
const THIS_MODEL: &str = "This Model";
/// The label of the Materials library's.
const MATERIALS_LIBRARY: &str = "Materials Library";

/// The library's materials; none before it is read.
fn library(state: &AppState) -> &[Material] {
    state.libraries.materials.as_deref().map_or(&[], |library: &MaterialLibrary| library.materials.as_slice())
}

/// Changing `model`'s node at `path` (the root for the model itself), kept at `place`, to be drawn
/// in `material`.
fn drawn_in(model: &Model, place: ModelPlace, path: &NodePath, material: Option<MaterialRef>) -> Command {
    place.edit(&model.id, ModelEdit::Draw { node: path.clone(), material })
}

/// `command` labelled `label`, then `then` (the editor showing what it made).
fn action_then(state: &AppState, label: impl Into<String>, command: Command, then: Command) -> ActionVm {
    action(state, label, command).then(then)
}

/// The Material editor of model `id`, showing `material`.
fn editor(model: &str, material: Option<MaterialRef>) -> Command {
    shell(ShellCmd::OpenDialog(Dialog::Materials { model: model.to_owned(), material }))
}

/// The Material field of the model at `path` of `editor`'s model (the root for the model itself):
/// the model's own materials, then the library's, each with its swatch, then Materials… for a
/// model of the Models library; refused where the editor is.
pub(super) fn field(editor: &Editor, path: &NodePath) -> SelectFieldVm {
    let (state, model, place, locked) = (editor.state, editor.model, editor.place, editor.locked);
    let current = match path.is_root() {
        true => model.appearance.as_ref(),
        false => model.root.at(path).and_then(|node| node.appearance.as_ref()),
    };
    let own = model.materials.iter().map(|material| (material, MaterialRef::Model(material.id.clone())));
    let libraries =
        library(state).iter().map(|material| (material, MaterialRef::Library(material.id.clone())));
    let (own, libraries): (Vec<_>, Vec<_>) = (own.collect(), libraries.collect());
    let mut groups = Vec::new();
    let mut start = 0;
    for (label, count) in [(THIS_MODEL, own.len()), (MATERIALS_LIBRARY, libraries.len())] {
        if count > 0 {
            groups.push(SelectGroupVm { label: label.to_owned(), options: start..start + count });
        }
        start += count;
    }
    let listed: Vec<(&Material, MaterialRef)> = own.into_iter().chain(libraries).collect();
    let options = listed
        .iter()
        .map(|(material, chosen)| {
            action(state, material.name.clone(), drawn_in(model, place, path, Some(chosen.clone())))
                .refused_for(locked)
        })
        .collect();
    let selected = listed.iter().position(|(_, chosen)| current == Some(chosen));
    // A model that comes with the app keeps its material.
    let clear = current
        .filter(|_| locked.is_none())
        .map(|_| action(state, "Clear Material", drawn_in(model, place, path, None)));
    SelectFieldVm {
        swatches: listed.iter().map(|(material, _)| Finish::material(material)).collect(),
        groups,
        clear,
        // The Material editor edits the Models library's models.
        footer: (place == ModelPlace::Library).then(|| {
            action(state, "Materials…", self::editor(&model.id, current.cloned())).with_icon(IconId::Pencil)
        }),
        ..SelectFieldVm::new("Appearance", options, selected).with_placeholder("Select Appearance")
    }
}

/// A name for a new material of `materials`: Material, numbered after the first.
fn new_name(materials: &[Material]) -> String {
    let name = |n: usize| match n {
        1 => "Material".to_owned(),
        n => format!("Material {n}"),
    };
    let n = (1..).find(|n| materials.iter().all(|material| material.name != name(*n))).unwrap_or(1);
    name(n)
}

/// A copy of `material` under a new id among `materials`.
fn copy_into(material: &Material, materials: &[Material]) -> Material {
    Material { id: new_material_id(materials, &material.name), ..material.clone() }
}

/// The Material editor of model `id`: the library's and its own materials, `shown` edited.
pub(super) fn dialog(state: &AppState, id: &str, shown: Option<&MaterialRef>) -> MaterialsDialogVm {
    let info = state.model_library.list.iter().flatten().find(|info| info.id == id);
    let library = library(state);
    let locked = info.filter(|info| info.bundled).map(|_| COPY_FIRST);
    let open = |material: Option<MaterialRef>| editor(id, material);
    let item = |material: &Material, place: MaterialRef, remove: Command, copy: Option<ActionVm>| {
        let is_shown = shown == Some(&place);
        // Removing a model's own material shown leaves none shown; a library material's removal
        // is asked first, and its answer goes back to the editor.
        let leaves_none = is_shown && matches!(place, MaterialRef::Model(_));
        let remove = match leaves_none {
            true => action_then(state, "Remove", remove, open(None)),
            false => action(state, "Remove", remove),
        }
        .with_icon(IconId::Trash2);
        let remove = match place {
            MaterialRef::Model(_) => remove.refused_for(locked),
            MaterialRef::Library(_) => remove,
        };
        let mut item = TreeItemVm::new(RowId::material(&place), IconId::Box, material.name.clone());
        item.swatch = Some(Finish::material(material));
        item.selected = is_shown;
        item.select = Some(SelectVm::new(vec![open(Some(place))]));
        // The menu belongs to its row: its entries say the verb.
        item.menu = copy
            .iter()
            .chain([&remove])
            .map(|action| MenuEntryVm::action(ActionVm { icon: None, ..action.clone() }))
            .collect();
        item.actions = vec![TreeActionVm::Action(remove)];
        TreeNodeVm::item(item)
    };
    let group = |row: RowId, label: &str, add: ActionVm, children: Vec<TreeNodeVm>| {
        let mut group = TreeGroupVm::new(row, IconId::Folder, label);
        group.menu = vec![MenuEntryVm::action(ActionVm { icon: None, ..add.clone() })];
        group.actions = vec![TreeActionVm::Action(add)];
        group.children = children;
        TreeNodeVm::group(group)
    };
    let library_items = library
        .iter()
        .map(|material| {
            let place = MaterialRef::Library(material.id.clone());
            // A library material is shared by every model: removing it is asked first.
            let ask = Dialog::ConfirmRemoveMaterial {
                model: id.to_owned(),
                id: material.id.clone(),
                name: material.name.clone(),
            };
            let remove = shell(ShellCmd::OpenDialog(ask));
            let copy = info.map(|info| {
                let copied = copy_into(material, &info.model.materials);
                let opened = open(Some(MaterialRef::Model(copied.id.clone())));
                let put = model_edit(&info.model.id, ModelEdit::PutMaterial { material: copied });
                action_then(state, "Copy to Model", put, opened).with_icon(IconId::Copy).refused_for(locked)
            });
            item(material, place, remove, copy)
        })
        .collect();
    let added = Material::new(&new_material_id(library, "material"), &new_name(library));
    let library_add = action_then(
        state,
        "Add Material",
        Command::Material(MaterialCmd::Put(Box::new(added.clone()))),
        open(Some(MaterialRef::Library(added.id))),
    )
    .with_icon(IconId::Plus);
    let library_group = group(RowId::materials(true), MATERIALS_LIBRARY, library_add, library_items);
    let model_group = info.map(|info| {
        let model = &info.model;
        let items = model
            .materials
            .iter()
            .map(|material| {
                let place = MaterialRef::Model(material.id.clone());
                let copied = copy_into(material, library);
                let opened = open(Some(MaterialRef::Library(copied.id.clone())));
                let copy = action_then(
                    state,
                    "Copy to Library",
                    Command::Material(MaterialCmd::Put(Box::new(copied))),
                    opened,
                )
                .with_icon(IconId::Copy);
                let remove = model_edit(&model.id, ModelEdit::RemoveMaterial { id: material.id.clone() });
                item(material, place, remove, Some(copy))
            })
            .collect();
        let added =
            Material::new(&new_material_id(&model.materials, "material"), &new_name(&model.materials));
        let opened = open(Some(MaterialRef::Model(added.id.clone())));
        let add = model_edit(&model.id, ModelEdit::PutMaterial { material: added });
        let add = action_then(state, "Add Material", add, opened).with_icon(IconId::Plus).refused_for(locked);
        group(RowId::materials(false), THIS_MODEL, add, items)
    });
    let editor = shown.and_then(|shown| {
        let (material, place, locked) = match shown {
            MaterialRef::Library(id) => {
                (library.iter().find(|material| material.id == *id)?, MaterialPlace::Library, None)
            }
            MaterialRef::Model(id) => {
                let model = &info?.model;
                (model.own_material(id)?, MaterialPlace::Model(model.id.clone()), locked)
            }
        };
        Some(material_editor(material, place, locked))
    });
    MaterialsDialogVm {
        title: "Materials",
        tree: TreeVm::without_search([model_group, Some(library_group)].into_iter().flatten().collect()),
        editor,
        empty: EmptyVm::new("No material selected"),
        close: close(state),
    }
}

/// The fields of `material`, kept at `place`, refused for `locked`.
fn material_editor(material: &Material, place: MaterialPlace, locked: Option<&str>) -> MaterialEditorVm {
    let key = match &place {
        MaterialPlace::Library => format!("library:{}", material.id),
        MaterialPlace::Model(model) => format!("model:{model}:{}", material.id),
    };
    let target = |field: MaterialField| {
        Box::new(MaterialFieldTarget { place: place.clone(), material: Box::new(material.clone()), field })
    };
    let text = |label: &str, value: &str, field: MaterialField| {
        TextFieldVm::new(label, value, TextTarget::Material(target(field))).locked(locked)
    };
    let factor = |label: &str, value: f64, field: MaterialField, hint: &str| {
        NumberFieldVm::new(label, Some(value), NumberTarget::Material(target(field)))
            .with_key(label.to_lowercase())
            .with_hint(Some(hint))
            .with_range(Some((0.0, 1.0)))
            .with_decimals(Some(2))
            .locked(locked)
    };
    MaterialEditorVm {
        key,
        title: material.name.clone(),
        swatch: Finish::material(material),
        name: text("Name", &material.name, MaterialField::Name).with_placeholder("Name of Material"),
        color: text("Colour", &material.color, MaterialField::Color).with_placeholder("Select Colour"),
        metallic: factor(
            "Metallic",
            material.metallic,
            MaterialField::Metallic,
            "0 is a dielectric, 1 a metal.",
        ),
        roughness: factor(
            "Roughness",
            material.roughness,
            MaterialField::Roughness,
            "0 is a mirror, 1 fully matte.",
        ),
        opacity: factor(
            "Opacity",
            material.opacity,
            MaterialField::Opacity,
            "1 is opaque, 0 fully see-through.",
        ),
        clearcoat: factor("Clearcoat", material.clearcoat, MaterialField::Clearcoat, "0 is none, 1 full."),
        clearcoat_roughness: factor(
            "Clearcoat Roughness",
            material.clearcoat_roughness,
            MaterialField::ClearcoatRoughness,
            "0 is a glossy layer, 1 a matte one.",
        ),
        emission: text("Emission", &material.emission, MaterialField::Emission)
            .with_placeholder("Select Colour")
            .with_hint(Some("Black gives off no light.")),
    }
}

/// Removing material `id` from the Materials library, which cannot be undone; either answer goes
/// back to the Material editor of `model`.
pub(super) fn confirm_remove(state: &AppState, model: &str, id: &str, name: &str) -> ConfirmVm {
    let back = |material: Option<MaterialRef>| {
        shell(ShellCmd::OpenDialog(Dialog::Materials { model: model.to_owned(), material }))
    };
    ConfirmVm {
        title: format!("Remove {name}?"),
        body: "Models drawn in it are drawn in their own colours.".to_owned(),
        actions: vec![
            action(state, "Cancel", back(Some(MaterialRef::Library(id.to_owned())))),
            action(state, "Remove", Command::Material(MaterialCmd::Remove(id.to_owned()))),
        ],
        destructive: true,
        outside_closes: true,
    }
}
