//! The models store as Home and the Models dialog show it (P25).

use openspindle_ports::Reason;
use openspindle_ports::composition::Category;
use openspindle_ports::host::{ModelAssetInfo, ModelInfo};

#[derive(Clone, Debug, Default)]
pub struct ModelsView {
    /// The library's models (the user's own, then those that come with the app), once listed;
    /// listed again at start, whenever the dialog opens and after each change.
    pub list: Option<Vec<ModelInfo>>,
    /// The meshes the models are drawn with, listed with them.
    pub meshes: Option<Vec<ModelAssetInfo>>,
    /// The file being added, while one is; empty while the user picks the files.
    pub busy: Option<String>,
    /// One line per file the last add could not take ("vise.step: …").
    pub failures: Vec<Reason>,
    /// Why the library could not be listed.
    pub error: Option<String>,
    /// The category the Models dialog lists; None lists them all. Other lists those of no other.
    pub filter: Option<Category>,
}
