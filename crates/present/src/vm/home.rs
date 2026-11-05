//! Home's view model: Import NC Files and Connect Autodesk Fusion, the Autodesk Fusion documents
//! to import from, the recent projects and the models.

use super::{
    ActionVm, AlertVm, EmptyLook, EmptyVm, HeaderVm, LoadVm, LoadingVm, ModelCardVm, SelectFieldVm, StatusVm,
};

/// Home, where the app starts while no project is loaded.
#[derive(Clone, Debug, PartialEq)]
pub struct HomeVm {
    /// Import NC Files, a button at the top of the page.
    pub import_files: ActionVm,
    /// Connect Autodesk Fusion (its dialog), beside it, while Fusion is not connected.
    pub connect_fusion: Option<ActionVm>,
    /// The Autodesk Fusion documents, one tile each: a click has Fusion send all its setups, and
    /// Refresh and Disconnect at its header's end.
    pub fusion: HomeSectionVm,
    /// The projects opened or saved last that are still on disk.
    pub recent: HomeSectionVm,
    /// The library's models (machines, fixtures), a click opening the model's document.
    pub models: HomeSectionVm,
}

/// A row of tiles under its header.
#[derive(Clone, Debug, PartialEq)]
pub struct HomeSectionVm {
    /// Its title, with its actions at the end (Refresh) and, beside the title, the work under way
    /// on the section (Adding vise.glb…).
    pub header: HeaderVm,
    /// Under the header, filtering the tiles: Models' Machines and Fixtures.
    pub filter: Option<SelectFieldVm>,
    /// "2 files could not be added", one line per file.
    pub failures: Option<AlertVm>,
    /// The tiles; while there are none and they are being read, the work under way; if they could
    /// not be listed, why.
    pub tiles: LoadVm<Vec<HomeCardVm>>,
    /// Shown in place of the tiles while there are none.
    pub empty: EmptyVm,
}

impl HomeSectionVm {
    /// A section with its `title` and `empty` state (in a frame), and none of the rest.
    pub fn new(title: &'static str, empty: EmptyVm) -> Self {
        Self {
            header: HeaderVm::new(title),
            filter: None,
            failures: None,
            tiles: LoadVm::Ready(Vec::new()),
            empty: empty.with_look(EmptyLook::Outlined),
        }
    }

    /// The same section, `actions` at its header's end.
    pub fn with_actions(mut self, actions: Vec<ActionVm>) -> Self {
        self.header.actions = actions;
        self
    }

    /// The same section, `progress` beside its title.
    pub fn with_progress(mut self, progress: Option<LoadingVm>) -> Self {
        self.header.status = progress.map(StatusVm::Loading);
        self
    }

    /// The same section showing `tiles`: the work under way while there are none and `loading`
    /// says they are being read, `error` if they could not be listed.
    pub fn with_tiles(
        mut self,
        tiles: Vec<HomeCardVm>,
        loading: Option<LoadingVm>,
        error: Option<&str>,
    ) -> Self {
        let loading = loading.filter(|_| tiles.is_empty());
        self.tiles = LoadVm::of(loading, error, || tiles);
        self
    }
}

/// A design, a project or a model as a tile: its picture (else its icon), its name and a line
/// under it; choosing it emits its `open` action, whose tooltip gives a fact (a path).
#[derive(Clone, Debug, PartialEq)]
pub struct HomeCardVm {
    /// What the tile's egui id is salted with.
    pub key: String,
    pub card: ModelCardVm,
}
