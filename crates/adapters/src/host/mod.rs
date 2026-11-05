//! The host services (`openspindle-host`) as the ports' host traits, one file per service; the
//! bundled assets (`AssetDir`) and the model store over them, the Models library and the
//! project's models; and the stand-ins for what a run goes without (`off`).

pub mod assets;
pub mod diagnostics;
pub mod files;
pub mod fusion;
pub mod fusion_add_in;
pub mod kicad;
pub mod last_device;
pub mod model_store;
pub mod models;
pub mod off;
pub mod pcb;
pub mod pictures;
pub mod prefs;
pub mod reports;
pub mod simulator;
pub mod storage;
pub mod storage_libraries;
pub mod storage_profiles;

pub use assets::AssetDir;
pub use diagnostics::HostDiagnostics;
pub use files::HostFiles;
pub use fusion::HostFusion;
pub use fusion_add_in::HostFusionAddIn;
pub use kicad::HostKicad;
pub use last_device::HostLastDevice;
pub use model_store::DomainModelStore;
pub use models::HostModels;
pub use off::{NoDialogs, NoFusion, NoPictureRenderer, NoSimulator};
pub use pcb::HostPcb;
pub use pictures::HostPictures;
pub use prefs::HostPrefs;
pub use reports::HostReports;
pub use simulator::HostSimulator;
pub use storage::{HostStorage, HostToolCatalogs};
