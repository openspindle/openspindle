//! Home's tiles' pictures, while Home shows: each recent project's, found in the data folder for
//! its file as it is now, else drawn from the file read on its own (never opened in the app) and
//! kept there; and each Autodesk Fusion design's thumbnail, found there for when it last changed, else
//! asked of Fusion and kept. One project and one design at a time, off the UI thread. And the
//! model cards' pictures, found there or drawn and kept the same way, one model at a time.

use super::*;
use crate::state::{DESIGN_PICTURE, HomePicture, model_picture_id, model_picture_parts};
use openspindle_ports::host::{Picture, PictureLookup, PictureSource};
use openspindle_ports::{
    Finish, Frame3, FusionPort, HostError, Millis, ModelStore, PictureCache, PictureRenderer,
    ProjectRepository, Rgb, ToolpathProvider, WorkspaceDoc, WorkspaceEngine,
};

/// Why a picture could not be had, for the log.
type Made = Result<Option<Picture>, String>;

impl Core {
    /// Counts Home's showings, and finds or makes the next pictures its tiles need.
    pub(super) fn home_pictures(&mut self) {
        let showing = self.state.shell.page == Page::Home;
        let home = &mut self.state.home;
        if showing && !home.showing {
            home.showings += 1;
        }
        home.showing = showing;
        if !showing {
            return;
        }
        if !home.pruned {
            home.pruned = true;
            let pictures = self.services.pictures.clone();
            self.spawn(async move {
                if let Err(error) = pictures.prune().await {
                    log::warn!("Home's pictures of files that are gone were not dropped: {error}");
                }
            });
        }
        self.next_project_picture();
        self.next_design_picture();
    }

    /// The first recent project not looked up at this showing of Home.
    fn next_project_picture(&mut self) {
        let home = &self.state.home;
        if home.project_busy {
            return;
        }
        let showing = home.showings;
        let recent = &self.state.prefs.prefs.recent_projects;
        let Some(path) = recent
            .iter()
            .find(|path| home.projects.get(*path).is_none_or(|picture| picture.checked != Some(showing)))
            .cloned()
        else {
            return;
        };
        let home = &mut self.state.home;
        home.project_busy = true;
        let entry = home.projects.entry(path.clone()).or_default();
        entry.pending = true;
        let services = (
            self.services.pictures.clone(),
            self.services.projects.clone(),
            self.services.workspace.clone(),
            self.services.toolpaths.clone(),
            self.services.picture_renderer.clone(),
            self.services.model_store.clone(),
        );
        let inbox = self.inbox.clone();
        self.spawn(async move {
            let made = project_picture(services, path.clone()).await;
            let done = move |core: &mut Core| {
                core.state.home.project_busy = false;
                let entry = core.state.home.projects.entry(path.clone()).or_default();
                picture_made(entry, made, showing, &path.display().to_string());
            };
            inbox.post(Event::Done(Box::new(done))).await;
        });
    }

    /// The first design without a thumbnail for how it is now: asked for only while Fusion is
    /// connected and idle.
    fn next_design_picture(&mut self) {
        let fusion = &self.state.fusion;
        let home = &self.state.home;
        let busy =
            crate::availability::fusion::busy(&self.state) || self.state.work.is(&Work::FusionDocuments);
        if home.design_busy || !fusion.status.connected || busy {
            return;
        }
        // The designs of the active project, the latest changed first.
        let mut designs: Vec<(&str, Option<Millis>, bool)> = fusion
            .documents
            .iter()
            .flatten()
            .map(|document| (document.id.as_str(), document.updated_at, document.open))
            .collect();
        designs.sort_by_key(|(_, updated_at, _)| std::cmp::Reverse(*updated_at));
        let version = |at: Option<Millis>| at.unwrap_or(0);
        let Some((id, updated_at, open)) = designs.into_iter().find(|(id, updated_at, open)| {
            home.designs
                .get(*id)
                .is_none_or(|picture| picture.checked != Some(version(*updated_at)) || picture.drawn != *open)
        }) else {
            return;
        };
        let (id, updated_at) = (id.to_owned(), updated_at);
        let checked = version(updated_at);
        let home = &mut self.state.home;
        home.design_busy = true;
        let entry = home.designs.entry(id.clone()).or_default();
        entry.pending = true;
        entry.drawn = open;
        let (pictures, fusion) = (self.services.pictures.clone(), self.services.fusion.clone());
        let inbox = self.inbox.clone();
        self.spawn(async move {
            let made = design_picture(&*pictures, &*fusion, id.clone(), updated_at, open).await;
            let done = move |core: &mut Core| {
                core.state.home.design_busy = false;
                let entry = core.state.home.designs.entry(id.clone()).or_default();
                picture_made(entry, made, checked, &format!("the Fusion design {id}"));
            };
            inbox.post(Event::Done(Box::new(done))).await;
        });
    }

    /// The designs listed again: those whose thumbnail failed are asked for again.
    pub(super) fn retry_design_pictures(&mut self) {
        for picture in self.state.home.designs.values_mut().filter(|picture| picture.failed) {
            picture.checked = None;
        }
    }

    /// Finds or makes the next picture a model card needs: one model at a time, each once a
    /// session.
    pub(super) fn model_pictures(&mut self) {
        let revision = self.state.revision;
        if self.state.home.model_busy || self.state.home.models_scanned == Some(revision) {
            return;
        }
        let Some(ModelPicture { id, parts, finish, own_colours }) = self.next_model_picture() else {
            self.state.home.models_scanned = Some(revision);
            return;
        };
        let home = &mut self.state.home;
        home.model_busy = true;
        home.models.entry(id.clone()).or_default().pending = true;
        let services = (
            self.services.pictures.clone(),
            self.services.model_store.clone(),
            self.services.picture_renderer.clone(),
        );
        let doc = self.state.workspace.doc.clone();
        let inbox = self.inbox.clone();
        self.spawn(async move {
            let made = model_picture(services, doc, id.clone(), parts, finish, own_colours).await;
            let done = move |core: &mut Core| {
                core.state.home.model_busy = false;
                let entry = core.state.home.models.entry(id.clone()).or_default();
                picture_made(entry, made, 0, &format!("the model {id}"));
            };
            inbox.post(Event::Done(Box::new(done))).await;
        });
    }

    /// The first model the cards show without a picture found or made this session, and the
    /// finish it is drawn in: the setups' parts as the 3D view draws them, the Models library's
    /// meshes in their own colour, then the library's models, in their material. A model shown in
    /// several places is drawn once, as the first of them.
    fn next_model_picture(&self) -> Option<ModelPicture> {
        let unseen = |id: &String| !self.state.home.models.contains_key(id);
        let looked_up = |model: &ModelRef| model_picture_id(model).filter(unseen);
        let alone = |model: &ModelRef| vec![(model.clone(), Frame3::IDENTITY)];
        let library = self.state.libraries.materials.as_deref();
        let own = |id: String, parts: ModelParts, finish: Finish| ModelPicture {
            id,
            parts,
            finish,
            own_colours: true,
        };
        let parts = self.state.workspace.outline.setups.iter().filter_map(|plate| plate.part());
        for part in parts {
            let Some(mesh) = &part.mesh else { continue };
            if let Some(id) = looked_up(&mesh.source) {
                let material =
                    part.appearance.as_deref().and_then(|id| library?.material(id)).map(Finish::material);
                let Some(finish) = part.finish.or(material) else {
                    return Some(own(id, alone(&mesh.source), Finish::default()));
                };
                let finish = Finish { opacity: 1.0, ..finish };
                return Some(ModelPicture { id, parts: alone(&mesh.source), finish, own_colours: false });
            }
        }
        let coloured = |appearance: Option<&str>| {
            appearance
                .and_then(rgb_of)
                .map_or_else(Finish::default, |colour| Finish::matte(colour, FINISH_ROUGHNESS))
        };
        for listed in self.state.model_library.meshes.iter().flatten() {
            let model = ModelRef::Library { id: listed.id.clone() };
            if let Some(id) = looked_up(&model) {
                return Some(own(id, alone(&model), coloured(listed.appearance.as_deref())));
            }
        }
        // The library's models: one of parts or of a material drawn whole, any other by the first
        // mesh it draws.
        for listed in self.state.model_library.list.iter().flatten() {
            let finish = Finish::model(&listed.model, library);
            if let Some((id, parts)) =
                model_picture_parts(listed, finish.as_ref()).filter(|(id, _)| unseen(id))
            {
                return Some(match finish {
                    Some(finish) => ModelPicture { id, parts, finish, own_colours: false },
                    None => own(id, parts, coloured(listed.appearance.as_deref())),
                });
            }
            let Some(model) = &listed.drawn else { continue };
            if let Some(id) = looked_up(model) {
                return Some(own(id, alone(model), coloured(listed.appearance.as_deref())));
            }
        }
        None
    }
}

/// A model's picture to make: what it is kept by, its parts, the finish it is drawn in and
/// whether its parts are drawn in their own colours.
struct ModelPicture {
    id: String,
    parts: ModelParts,
    finish: Finish,
    own_colours: bool,
}

/// How rough the finish of a model's picture is, drawn in a colour of its own.
const FINISH_ROUGHNESS: f32 = 0.6;

/// `#rrggbb` as a colour.
fn rgb_of(text: &str) -> Option<Rgb> {
    let digits = text.strip_prefix('#')?;
    let value = u32::from_str_radix(digits, 16).ok().filter(|_| digits.len() == 6)?;
    Some(Rgb::hex(value))
}

/// Puts what was found or made for a tile in its entry, checked at `checked`.
fn picture_made(entry: &mut HomePicture, made: Made, checked: u64, of: &str) {
    entry.pending = false;
    entry.checked = Some(checked);
    match made {
        Ok(picture) => {
            entry.failed = false;
            entry.picture = picture;
        }
        Err(error) => {
            log::warn!("There is no picture of {of}: {error}");
            entry.failed = true;
        }
    }
}

type ProjectServices = (
    Arc<dyn PictureCache>,
    Arc<dyn ProjectRepository>,
    Arc<dyn WorkspaceEngine>,
    Arc<dyn ToolpathProvider>,
    Arc<dyn PictureRenderer>,
    Arc<dyn openspindle_ports::ModelStore>,
);

/// The project's picture, kept or drawn now and kept; None when the file is gone or has no setup.
async fn project_picture(
    (pictures, projects, workspace, toolpaths, renderer, models): ProjectServices,
    path: PathBuf,
) -> Made {
    let source = PictureSource::Project(path.clone());
    let stamp = match pictures.lookup(source.clone()).await.map_err(|error| error.to_string())? {
        PictureLookup::Kept(picture) => return Ok(Some(picture)),
        PictureLookup::Gone => return Ok(None),
        PictureLookup::Missing { stamp } => stamp,
    };
    let doc = projects.open(path).await.map_err(|error| error.to_string())?.doc;
    let outline = workspace.outline(&doc).map_err(|error| error.to_string())?;
    // The first setup's.
    let Some(first) = outline.setups.first() else { return Ok(None) };
    let plate = first.id.clone();
    // Its part's model, read now: the picture is drawn off the runtime.
    let part = match first.part().and_then(|part| part.mesh.as_ref()) {
        Some(mesh) => models.read(&doc, &mesh.source).await.ok(),
        None => None,
    };
    let toolpath = {
        let (doc, plate) = (doc.clone(), plate.clone());
        tokio::task::spawn_blocking(move || toolpaths.compute(&doc, &plate)).await
    };
    // Without its toolpath (none to compute, or it does not compile), the stock and part alone.
    let toolpath = match toolpath {
        Ok(Ok(toolpath)) => Some(toolpath),
        Ok(Err(_)) | Err(_) => None,
    };
    let picture = tokio::task::spawn_blocking(move || renderer.setup(outline, plate, part, toolpath, stamp))
        .await
        .map_err(|error| error.to_string())?
        .map_err(|error| error.to_string())?;
    if let Err(error) = pictures.keep(source, picture.clone()).await {
        log::warn!("A project's picture was not kept: {error}");
    }
    Ok(Some(picture))
}

type ModelServices = (Arc<dyn PictureCache>, Arc<dyn ModelStore>, Arc<dyn PictureRenderer>);

/// A model's parts, each where it is in the model's frame: one at the origin for a model of one
/// piece.
type ModelParts = Vec<(ModelRef, Frame3)>;

/// The model's picture, kept or drawn now and kept: its parts' bytes read through the model store
/// (from the assets, the Models library or `doc`) and drawn together in `finish`, or in their own
/// colours.
async fn model_picture(
    (pictures, models, renderer): ModelServices,
    doc: WorkspaceDoc,
    id: String,
    parts: ModelParts,
    finish: Finish,
    own_colours: bool,
) -> Made {
    let source = PictureSource::Model { id };
    let stamp = match pictures.lookup(source.clone()).await.map_err(|error| error.to_string())? {
        PictureLookup::Kept(picture) => return Ok(Some(picture)),
        PictureLookup::Gone => return Ok(None),
        PictureLookup::Missing { stamp } => stamp,
    };
    // A model of the Models library or the project in its own colours, a bundled one in its
    // fixture's.
    let own_colours = own_colours
        && parts
            .iter()
            .all(|(model, _)| matches!(model, ModelRef::Library { .. } | ModelRef::Project { .. }));
    let mut read = Vec::with_capacity(parts.len());
    for (model, placement) in parts {
        let glb = models.read(&doc, &model).await.map_err(|error| error.to_string())?;
        read.push((glb, placement));
    }
    let picture = tokio::task::spawn_blocking(move || renderer.model(read, finish, own_colours, stamp))
        .await
        .map_err(|error| error.to_string())?
        .map_err(|error| error.to_string())?;
    if let Err(error) = pictures.keep(source, picture.clone()).await {
        log::warn!("A model's picture was not kept: {error}");
    }
    Ok(Some(picture))
}

/// The design's picture, kept or asked of Fusion now and kept: drawn there at `DESIGN_PICTURE`
/// while it is `open`, else its thumbnail. A design with no time of change is asked for each
/// session and not kept.
async fn design_picture(
    pictures: &dyn PictureCache,
    fusion: &dyn FusionPort,
    id: String,
    updated_at: Option<Millis>,
    open: bool,
) -> Made {
    let size = open.then_some(DESIGN_PICTURE);
    let source =
        updated_at.map(|updated_at| PictureSource::FusionDocument { id: id.clone(), updated_at, size });
    let stamp = match &source {
        Some(source) => match pictures.lookup(source.clone()).await.map_err(|error| error.to_string())? {
            PictureLookup::Kept(picture) => return Ok(Some(picture)),
            PictureLookup::Gone => return Ok(None),
            PictureLookup::Missing { stamp } => stamp,
        },
        None => "0".to_owned(),
    };
    let png = fusion.thumbnail(id, DESIGN_PICTURE).await.map_err(|error: HostError| error.to_string())?;
    let Some(png) = png else { return Ok(None) };
    let picture = Picture { stamp, light: png, dark: None };
    if let Some(source) = source
        && let Err(error) = pictures.keep(source, picture.clone()).await
    {
        log::warn!("A Fusion design's thumbnail was not kept: {error}");
    }
    Ok(Some(picture))
}
