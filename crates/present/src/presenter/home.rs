//! Home: Import NC files and, while Autodesk Fusion is not connected, Connect Autodesk Fusion; the
//! Autodesk Fusion documents (a click has Fusion send all their setups), and the recent projects
//! still on disk.

use std::borrow::Cow;
use std::path::Path;

use openspindle_app::{AppState, Command, Dialog, HomePicture, ImportCmd, ProjectCmd, ShellCmd, Work};
use openspindle_ports::host::FusionDocument;

use super::{action, shell};
use crate::icon::IconId;
use crate::image::{ImageKey, ImageVm};
use crate::vm::{
    ActionVm, EmptyVm, HomeCardVm, HomeSectionVm, HomeVm, LoadingVm, ModelCardVm, ModelPictureVm,
};

pub(super) fn vm(state: &AppState) -> HomeVm {
    HomeVm {
        import_files: action(state, "Import NC Files", Command::Import(ImportCmd::Files(None)))
            .with_tooltip(".nc, .cnc, .gcode, .tap, .ngc"),
        connect_fusion: (!state.fusion.status.connected)
            .then(|| action(state, "Connect Autodesk Fusion", shell(ShellCmd::OpenDialog(Dialog::Fusion)))),
        fusion: fusion(state),
        recent: recent(state),
        models: super::models::home(state),
    }
}

/// The documents open in Fusion that have a CAM setup, the latest changed first, then those
/// imported from before and not open now, the latest imported first: a click has Fusion send all
/// a document's setups with toolpaths, opening it first when it is not open. Refresh and
/// Disconnect at the header's end while Fusion is connected.
fn fusion(state: &AppState) -> HomeSectionVm {
    let fusion = &state.fusion;
    let empty = |title: &str, description: Option<String>| EmptyVm {
        icon: Some(IconId::Link2),
        description,
        ..EmptyVm::new(title)
    };
    let section =
        |actions: Vec<ActionVm>, tiles: Vec<HomeCardVm>, loading: Option<LoadingVm>, empty: EmptyVm| {
            HomeSectionVm::new("Autodesk Fusion Documents", empty)
                .with_actions(actions)
                .with_tiles(tiles, loading, None)
        };
    if !fusion.status.connected {
        return section(Vec::new(), Vec::new(), None, empty("Autodesk Fusion is not connected", None));
    }
    let refresh = action(state, "Refresh", Command::Import(ImportCmd::FusionRefresh));
    let disconnect = action(state, "Disconnect", Command::Import(ImportCmd::FusionDisconnect));
    let documents: &[FusionDocument] = fusion.documents.as_deref().unwrap_or_default();
    let with_setup = |document: &FusionDocument| document.open && document.setup_count.unwrap_or(0) > 0;
    // The open documents of the active project with a setup, the latest changed first; those
    // without a date last, as listed.
    let mut open: Vec<&FusionDocument> = documents.iter().filter(|document| with_setup(document)).collect();
    open.sort_by_key(|document| std::cmp::Reverse(document.updated_at));
    let mut tiles: Vec<HomeCardVm> =
        open.into_iter().map(|document| document_tile(state, document, None)).collect();
    // The documents imported from before, the latest first, that are not shown among the open.
    for imported in &state.prefs.prefs.imported_documents {
        if documents.iter().any(|document| document.id == imported.id && with_setup(document)) {
            continue;
        }
        let import =
            action(state, "Import", Command::Import(ImportCmd::FusionImportDocument(imported.id.clone())));
        let picture = match documents.iter().find(|document| document.id == imported.id) {
            Some(document) => document_picture(state, document),
            None => design_picture(state, &imported.id, IconId::Boxes),
        };
        let detail = Some("Not open".to_owned());
        tiles.push(tile(format!("fusion:{}", imported.id), picture, imported.name.clone(), detail, import));
    }
    let reading = state.work.get(&Work::FusionDocuments);
    let loading = reading.map(|underway| LoadingVm::new(super::reason_words::reason_text(&underway.doing)));
    // The add-in's own words are for the log, not the page.
    let description =
        fusion.error.as_ref().map(|_| "Autodesk Fusion's documents could not be read.".to_owned());
    let empty = empty("No open or recently imported documents", description);
    section(vec![refresh, disconnect], tiles, loading, empty)
}

/// A design's tile: a click has Fusion send all its setups (opening it first when it is not
/// open).
fn document_tile(state: &AppState, document: &FusionDocument, detail: Option<String>) -> HomeCardVm {
    let import =
        action(state, "Import", Command::Import(ImportCmd::FusionImportDocument(document.id.clone())));
    let picture = document_picture(state, document);
    tile(format!("fusion:{}", document.id), picture, document.name.clone(), detail, import)
}

/// A tile as a model tile without a model: `open` is what choosing it does.
fn tile(
    key: String,
    picture: ModelPictureVm,
    name: String,
    details: Option<String>,
    open: ActionVm,
) -> HomeCardVm {
    let card = ModelCardVm { model: None, name, details, picture, actions: Vec::new(), open: Some(open) };
    HomeCardVm { key, card }
}

/// The projects opened or saved last that are still files.
fn recent(state: &AppState) -> HomeSectionVm {
    let tiles = state
        .prefs
        .prefs
        .recent_projects
        .iter()
        .filter(|path| path.is_file())
        .map(|path| {
            let key = format!("home/project/{}", path.display());
            let picture = picture(state.home.projects.get(path), &key, IconId::FileText);
            let open = action(state, "Open", Command::Project(ProjectCmd::Open(Some(path.clone()))))
                .with_tooltip(path.display().to_string());
            tile(format!("recent:{}", path.display()), picture, name(path), None, open)
        })
        .collect();
    let open = action(state, "Open Project", Command::Project(ProjectCmd::Open(None)));
    let empty = EmptyVm::new("No recent projects").with_icon(IconId::FolderOpen).with_action(open);
    HomeSectionVm::new("Recent Projects", empty).with_tiles(tiles, None, None)
}

/// A design's picture: its model's, as the model cards draw it, once the Models library has it,
/// else what Fusion draws of it.
fn document_picture(state: &AppState, document: &FusionDocument) -> ModelPictureVm {
    let listed = state.model_library.list.as_deref().unwrap_or_default();
    match listed.iter().find(|model| model.key == document.key) {
        Some(model) => super::models::picture(state, model, IconId::Boxes),
        None => design_picture(state, &document.id, IconId::Boxes),
    }
}

/// A design's picture from Fusion.
fn design_picture(state: &AppState, id: &str, icon: IconId) -> ModelPictureVm {
    picture(state.home.designs.get(id), &format!("home/design/{id}"), icon)
}

/// A tile's picture as the app has it: waiting until it is first found or made, `icon` when
/// there is none. Its images are keyed by `key` and the picture's version.
pub(super) fn picture(found: Option<&HomePicture>, key: &str, icon: IconId) -> ModelPictureVm {
    let Some(found) = found else { return ModelPictureVm::Waiting };
    let Some(picture) = &found.picture else {
        return match found.waiting() {
            true => ModelPictureVm::Waiting,
            false => ModelPictureVm::Icon(icon),
        };
    };
    let image = |theme: &str, bytes: &std::sync::Arc<[u8]>| ImageVm {
        key: ImageKey(Cow::Owned(format!("{key}/{}{theme}", picture.stamp))),
        bytes: Some(bytes.clone()),
        fallback: icon,
    };
    ModelPictureVm::Ready {
        light: image("", &picture.light),
        dark: picture.dark.as_ref().map(|dark| image("-dark", dark)),
    }
}

/// A project's name: its file's, without the extension.
fn name(path: &Path) -> String {
    path.file_stem().map_or_else(|| path.display().to_string(), |stem| stem.to_string_lossy().into_owned())
}
