//! The stored libraries (`host::storage`), each a file in the data folder: the tool and stock
//! libraries (`storage_libraries`) and the device profiles (`storage_profiles`). Also the packaged
//! tool catalogs and tool library files, [`HostToolCatalogs`].

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use openspindle_domain::tools::tool::{create_tool, duplicate_tool};
use openspindle_formats::tool_library::catalog::{
    LoadedToolCatalog, catalog_for_tool, load_tool_catalogs, merge_catalog_tools,
};
use openspindle_formats::tool_library::library_file::import_tool_library;
use openspindle_host::storage::{StorageKey, StorageService};
use openspindle_ports::host::{
    LibraryEntry, LoadIssue, Loaded, MaterialLibrary, Profiles, StoredDoc, ToolCatalog, ToolCatalogs,
    ToolImport, ToolLibrary,
};
use openspindle_ports::{BoxFuture, HostError, StoragePort, Tool, ToolCatalogPort};

use super::{storage_libraries, storage_profiles};

/// The stored libraries, each a file in the data folder (`<user data>/storage`).
#[derive(Clone)]
pub struct HostStorage {
    service: Arc<StorageService>,
    directory: PathBuf,
    issues: Arc<Mutex<Vec<LoadIssue>>>,
}

impl HostStorage {
    pub fn new(user_data: &Path) -> Self {
        Self {
            service: Arc::new(StorageService::new(user_data)),
            directory: user_data.join("storage"),
            issues: Arc::new(Mutex::new(Vec::new())),
        }
    }

    pub(super) fn service(&self) -> &StorageService {
        &self.service
    }

    /// The file `key` is stored in, for messages.
    pub(super) fn file(&self, key: StorageKey) -> PathBuf {
        self.directory.join(format!("{}.json", key.name()))
    }

    /// Keeps what a load could not read, for the load-issues dialog.
    pub(super) fn note(&self, issue: LoadIssue) {
        if let Ok(mut issues) = self.issues.lock() {
            issues.push(issue);
        }
    }
}

impl std::fmt::Debug for HostStorage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HostStorage").field("directory", &self.directory).finish_non_exhaustive()
    }
}

impl StoragePort for HostStorage {
    fn load_tools(&self) -> BoxFuture<'_, Result<Loaded<ToolLibrary>, HostError>> {
        Box::pin(storage_libraries::load(self, StorageKey::Tools, StoredDoc::ToolLibrary, "tool library"))
    }

    fn save_tools(&self, library: ToolLibrary) -> BoxFuture<'_, Result<(), HostError>> {
        Box::pin(storage_libraries::save(self, StorageKey::Tools, library, "tool library"))
    }

    fn load_materials(&self) -> BoxFuture<'_, Result<Loaded<MaterialLibrary>, HostError>> {
        Box::pin(storage_libraries::load(
            self,
            StorageKey::Materials,
            StoredDoc::MaterialLibrary,
            "material library",
        ))
    }

    fn save_materials(&self, library: MaterialLibrary) -> BoxFuture<'_, Result<(), HostError>> {
        Box::pin(storage_libraries::save(self, StorageKey::Materials, library, "material library"))
    }

    fn load_profiles(&self) -> BoxFuture<'_, Result<Loaded<Profiles>, HostError>> {
        storage_profiles::load(self)
    }

    fn save_profiles(&self, profiles: Profiles) -> BoxFuture<'_, Result<(), HostError>> {
        storage_profiles::save(self, profiles)
    }

    fn load_issues(&self) -> Vec<LoadIssue> {
        self.issues.lock().map(|issues| issues.clone()).unwrap_or_default()
    }
}

// ---------------------------------------------------------------------------------------------
// The packaged tool catalogs and tool library files

/// The packaged tool catalogs in `<assets_root>/tool-libraries` (`catalogs.json` and the files it
/// lists), and tool library files, through `formats::tool_library`.
#[derive(Clone, Debug)]
pub struct HostToolCatalogs {
    directory: PathBuf,
}

impl HostToolCatalogs {
    pub fn new(assets_root: &Path) -> Self {
        Self { directory: assets_root.join("tool-libraries") }
    }
}

fn domain_catalogs(catalogs: &[ToolCatalog]) -> Vec<LoadedToolCatalog> {
    catalogs
        .iter()
        .map(|catalog| LoadedToolCatalog {
            id: catalog.id.clone(),
            name: catalog.name.clone(),
            tools: catalog.tools.clone(),
        })
        .collect()
}

/// The native library format: what Export writes, and Import reads back.
const NATIVE_FORMAT: &str = "openspindle-tool-library";

impl ToolCatalogPort for HostToolCatalogs {
    fn catalogs(&self) -> BoxFuture<'_, Result<ToolCatalogs, HostError>> {
        let directory = self.directory.clone();
        Box::pin(async move {
            let read = move || {
                let read_file = |file: &str| {
                    let path = directory.join(file);
                    std::fs::read(&path).map_err(|error| format!("{}: {error}", path.display()))
                };
                let (catalogs, error) = load_tool_catalogs(&read_file);
                let catalogs = catalogs
                    .iter()
                    .map(|catalog| ToolCatalog {
                        id: catalog.id.clone(),
                        name: catalog.name.clone(),
                        tools: catalog.tools.clone(),
                    })
                    .collect();
                ToolCatalogs { catalogs, error }
            };
            tokio::task::spawn_blocking(read)
                .await
                .map_err(|error| HostError::Format(format!("The tool catalogs could not be read: {error}")))
        })
    }

    fn merge(&self, stored: &[Tool], catalogs: &[ToolCatalog]) -> Vec<LibraryEntry> {
        let loaded = domain_catalogs(catalogs);
        merge_catalog_tools(stored, &loaded)
            .into_iter()
            .map(|tool| {
                let catalog = catalog_for_tool(&tool, &loaded).map(|catalog| catalog.id.clone());
                LibraryEntry { tool, catalog }
            })
            .collect()
    }

    fn new_tool(&self, existing: &[Tool]) -> Tool {
        create_tool(existing)
    }

    fn duplicate(&self, tool: &Tool, existing: &[Tool]) -> Tool {
        duplicate_tool(tool, existing)
    }

    fn import(
        &self,
        bytes: Arc<[u8]>,
        file_name: String,
        library: Vec<Tool>,
    ) -> BoxFuture<'_, Result<ToolImport, HostError>> {
        Box::pin(async move {
            let read = move || {
                import_tool_library(&bytes, &file_name, &library).map(|result| ToolImport {
                    tools: result.tools,
                    skipped: result.skipped,
                    warnings: result.warnings,
                })
            };
            tokio::task::spawn_blocking(read)
                .await
                .map_err(|error| HostError::Format(format!("The library could not be read: {error}")))?
                .map_err(HostError::Refused)
        })
    }

    fn export(&self, tools: Vec<Tool>) -> BoxFuture<'_, Result<Arc<[u8]>, HostError>> {
        Box::pin(async move {
            let document = serde_json::json!({
                "format": NATIVE_FORMAT,
                "version": 2,
                "units": "mm",
                "tools": tools,
            });
            serde_json::to_vec_pretty(&document)
                .map(Arc::from)
                .map_err(|error| HostError::Format(format!("Could not export the tool library: {error}")))
        })
    }
}
