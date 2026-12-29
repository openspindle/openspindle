//! The Models library: Home's Models (every model as a tile, the filters, Add Models…), the Models dialog (opened to add fixtures to a setup, or from the Models menu entry) and
//! the question before removing a model.

use openspindle_app::{
    AppState, Command, Dialog, DocumentSubject, ModelCmd, PrepareCmd, ShellCmd, Work, model_picture_parts,
};
use openspindle_ports::composition::Category;
use openspindle_ports::host::ModelInfo;
use openspindle_ports::{Finish, SetupId};

use super::model_card::model_picture;
use super::{action, close, count, shell};
use crate::format::size_text;
use crate::icon::IconId;
use crate::vm::{
    ActionVm, AlertVm, ConfirmVm, EmptyVm, HomeCardVm, HomeSectionVm, LoadingVm, ModelCardVm, ModelPictureVm,
    ModelsVm, SelectFieldVm, Severity,
};

/// Whether `model` is listed under `filter`: every model under none, those tagged with it
/// under a category.
fn listed(model: &ModelInfo, filter: Option<Category>) -> bool {
    filter.is_none_or(|category| model.categories.contains(&category))
}

/// The library's filters: All, Machines and Fixtures, the one listed shown.
fn filters(state: &AppState) -> SelectFieldVm {
    let view = &state.model_library;
    let filter = |label: &str, category: Option<Category>| {
        let command = Command::Model(ModelCmd::Filter(category));
        (view.filter == category, action(state, label, command))
    };
    SelectFieldVm::marked(
        "Filter",
        vec![
            filter("All", None),
            filter("Machines", Some(Category::Machine)),
            filter("Fixtures", Some(Category::Fixture)),
        ],
    )
}

/// What the library shows in place of its models once listed: "No models" for an empty
/// library, "No machines" for an empty filter; None while there are models to show.
fn empty(state: &AppState) -> Option<EmptyVm> {
    let view = &state.model_library;
    let list = view.list.as_ref()?;
    if list.iter().any(|model| listed(model, view.filter)) {
        return None;
    }
    let title = match (list.is_empty(), view.filter) {
        (true, _) | (_, None) => "No models",
        (false, Some(Category::Machine)) => "No machines",
        (false, Some(_)) => "No fixtures",
    };
    Some(EmptyVm::new(title).with_icon(IconId::Boxes))
}

/// "Adding vise.glb…" while a file is being added.
fn progress(state: &AppState) -> Option<LoadingVm> {
    let view = &state.model_library;
    view.busy.as_ref().filter(|file| !file.is_empty()).map(|file| LoadingVm::new(format!("Adding {file}…")))
}

/// "2 files could not be added", one line per file.
fn failures(state: &AppState) -> Option<AlertVm> {
    let view = &state.model_library;
    (!view.failures.is_empty()).then(|| {
        let files = count(view.failures.len(), "file", "files");
        AlertVm::of(Severity::Error, Some(format!("{files} could not be added")), None)
            .with_bullets(view.failures.iter().map(super::reason_words::reason_text).collect())
    })
}

/// "Add Models…", which asks for the files.
fn add_models(state: &AppState) -> ActionVm {
    action(state, "Add Models…", Command::Model(ModelCmd::Add(None))).with_icon(IconId::Plus)
}

pub(super) fn dialog(state: &AppState, plate: Option<&SetupId>) -> ModelsVm {
    let view = &state.model_library;
    let list = view.list.as_deref().unwrap_or_default();
    let mut empty = empty(state);
    if let Some(empty) = empty.as_mut().filter(|_| list.is_empty()) {
        empty.actions = vec![add_models(state)];
    }
    ModelsVm {
        title: match plate {
            Some(_) => "Add Model".to_owned(),
            None => "Models".to_owned(),
        },
        setup: plate.cloned(),
        filter: filters(state),
        add: add_models(state),
        progress: progress(state),
        loading: (view.list.is_none())
            .then(|| state.work.get(&Work::ListModels))
            .flatten()
            .map(|underway| LoadingVm::new(super::reason_words::reason_text(&underway.doing))),
        failures: failures(state),
        error: view.error.clone().map(|error| AlertVm::of(Severity::Error, None, Some(error))),
        empty,
        models: list
            .iter()
            .filter(|model| listed(model, view.filter))
            .map(|model| row(state, model, plate))
            .collect(),
        close: close(state),
    }
}

/// Opens model `id`'s document.
fn open(id: &str) -> Command {
    shell(ShellCmd::OpenDocument(DocumentSubject::Model(id.to_owned())))
}

/// `model`'s picture: the model drawn whole where it is made of parts, else the mesh it draws.
pub(super) fn picture(state: &AppState, model: &ModelInfo, icon: IconId) -> ModelPictureVm {
    let finish = Finish::model(&model.model, state.libraries.materials.as_deref());
    match model_picture_parts(model, finish.as_ref()) {
        Some((id, _)) => super::model_card::kept_picture(state, &id, icon),
        None => model_picture(state, model.drawn.as_ref(), icon),
    }
}

/// Home's Models: the library's models as tiles under the filters, each opening its document;
/// Add Models….
pub(super) fn home(state: &AppState) -> HomeSectionVm {
    let view = &state.model_library;
    let list = view.list.as_deref().unwrap_or_default();
    let mut none = empty(state).unwrap_or_else(|| EmptyVm::new("No models").with_icon(IconId::Boxes));
    none.actions = vec![add_models(state)];
    let tiles =
        list.iter().filter(|model| listed(model, view.filter)).map(|model| tile(state, model)).collect();
    let loading = state
        .work
        .get(&Work::ListModels)
        .map(|underway| LoadingVm::new(super::reason_words::reason_text(&underway.doing)));
    HomeSectionVm {
        filter: Some(filters(state)),
        failures: failures(state),
        ..HomeSectionVm::new("Models", none)
    }
    .with_actions(vec![ActionVm { icon: None, ..add_models(state) }])
    .with_progress(progress(state))
    .with_tiles(tiles, loading, view.error.as_deref())
}

/// A model as a tile: its picture, its name and what it is, opening its document.
fn tile(state: &AppState, model: &ModelInfo) -> HomeCardVm {
    let card = ModelCardVm {
        model: model.drawn.clone(),
        name: model.name.clone(),
        details: Some(details(model)),
        picture: picture(state, model, IconId::Box),
        actions: actions(state, model),
        open: Some(action(state, "Open", open(&model.id))),
    };
    HomeCardVm { key: format!("model:{}", model.id), card }
}

/// A model's row actions: Copy to My Models for one that comes with the app, Delete (which asks
/// first) for one of the user's own.
fn actions(state: &AppState, model: &ModelInfo) -> Vec<ActionVm> {
    if model.bundled {
        return super::design_inspector::copy_model(state, model).into_iter().collect();
    }
    let ask = Dialog::ConfirmRemoveModel { id: model.id.clone(), name: model.name.clone() };
    vec![action(state, "Delete", shell(ShellCmd::OpenDialog(ask))).with_icon(IconId::Trash2)]
}

/// A model of the dialog: choosing it opens its document, or for a setup adds an occurrence of it there.
fn row(state: &AppState, model: &ModelInfo, plate: Option<&SetupId>) -> HomeCardVm {
    let close = shell(ShellCmd::CloseDialog);
    let open = match plate {
        None => action(state, "Open", open(&model.id)).then(close),
        Some(plate) => add_to(state, model, plate, close),
    };
    let card = ModelCardVm {
        picture: picture(state, model, IconId::Box),
        model: model.drawn.clone(),
        name: model.name.clone(),
        details: Some(details(model)),
        actions: actions(state, model),
        open: Some(open),
    };
    HomeCardVm { key: format!("model:{}", model.id), card }
}

/// "Add" to `setup`, on the table's Origin, then `close`.
fn add_to(state: &AppState, model: &ModelInfo, plate: &SetupId, close: Command) -> ActionVm {
    let add = PrepareCmd::AddModel { setup: plate.clone(), model: model.id.clone() };
    action(state, "Add", Command::Prepare(add)).then(close)
}

/// "Fixture · 120 × 80 × 25 mm": what it is for and its size; a machine has no size of its own.
pub(super) fn details(model: &ModelInfo) -> String {
    let mut parts = Vec::new();
    let library = [Category::Machine, Category::Fixture];
    let labels: Vec<&str> = model
        .categories
        .iter()
        .filter(|category| library.contains(category))
        .map(|category| super::model_tree::category_label(*category))
        .collect();
    if !labels.is_empty() {
        parts.push(labels.join(", "));
    }
    let machine = model.categories.contains(&Category::Machine);
    if let Some(bounds) = model.bounds.as_ref().filter(|_| !machine) {
        let size = [0, 1, 2].map(|axis| bounds.max[axis] - bounds.min[axis]);
        parts.push(size_text(size));
    }
    parts.join(" · ")
}

/// Removing a model, which cannot be undone; Cancel closes the question.
pub(super) fn confirm_remove(state: &AppState, id: &str, name: &str) -> ConfirmVm {
    ConfirmVm {
        title: format!("Delete {name}?"),
        body: String::new(),
        actions: vec![
            action(state, "Cancel", shell(ShellCmd::CloseDialog)),
            action(state, "Delete", Command::Model(ModelCmd::Remove(id.to_owned()))),
        ],
        destructive: true,
        outside_closes: true,
    }
}
