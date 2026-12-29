//! The services a run of the app is made of, composed in one place for every run: the window's
//! (main.rs), the headless session's (`openspindle-automation`) and the drive example's. Each
//! runs the project domain, the machine controller and the host's services; the run says where
//! they keep what they store and whether it has Fusion and the built-in simulator
//! (`ComposeOptions`). The window adds its own three (`Composed::finish`); a headless run goes
//! without them (`Composed::headless`).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use openspindle_adapters::host::storage_profiles::DomainProfiles;
use openspindle_adapters::host::{
    AssetDir, DomainModelStore, HostDiagnostics, HostFiles, HostFusion, HostFusionAddIn, HostKicad,
    HostLastDevice, HostModels, HostPcb, HostPictures, HostPrefs, HostReports, HostSimulator, HostStorage,
    HostToolCatalogs, NoDialogs, NoFusion, NoPictureRenderer, NoSimulator,
};
use openspindle_adapters::{
    DomainConsoleRules, DomainDiagnosis, DomainImport, DomainToolpaths, DomainWorkspace, MachineAdapter,
    MachineCamera, MachineOptions,
};
use openspindle_control::{AgentsHub, AgentsSetup};
use openspindle_host::diagnostics::{AppLog, DiagnosticsSettingsStore};
use openspindle_host::reports::{ErrorReports, ReportsConfig};
use openspindle_ports::host::{NoNotifications, Notifications};
use openspindle_ports::{
    AgentsPort, AssetSource, CameraPort, ConsoleRules, DiagnosticsSettings, FileDialogs, FilesPort,
    FusionAddInPort, FusionPort, ImportPlanner, KicadPort, LastDevicePort, MachineDiagnosis, MachinePort,
    ModelStore, ModelsPort, PcbPort, PictureCache, PictureRenderer, PreferencesStore, ProfilesEngine,
    ProjectRepository, ReportsPort, Services, SimulatorControl, StoragePort, ToolCatalogPort,
    ToolpathProvider, WorkspaceEngine,
};

/// What the host services are made with.
pub struct Host {
    /// The data folder: the preferences, the last device, Fusion's pairing and the error
    /// reports' outbox.
    pub user_data: PathBuf,
    /// The app's log, whose level Settings › Privacy sets.
    pub log: Arc<AppLog>,
    /// The diagnostics settings (settings.json), shared with the error reports.
    pub settings: Arc<DiagnosticsSettingsStore>,
    /// The error reports, which the reports port lists.
    pub reports: Arc<ErrorReports>,
}

impl Host {
    /// A host for a run kept apart in `folder` (a scratch folder): its settings and error
    /// reports there, a log that is never written to a file, and no reports sent.
    pub fn scratch(folder: &Path) -> Self {
        let log = Arc::new(AppLog::default());
        let settings = Arc::new(DiagnosticsSettingsStore::new(folder));
        let config = ReportsConfig {
            dsn: None,
            release: format!("openspindle@{}", env!("CARGO_PKG_VERSION")),
            environment: "development".into(),
            outbox: folder.join("reports"),
        };
        let reports = ErrorReports::new(config, settings.clone(), log.clone());
        Self { user_data: folder.to_path_buf(), log, settings, reports }
    }
}

/// Autodesk Fusion's add-in.
pub enum Fusion {
    /// At its own ports, the pairing kept in the data folder: the app's.
    Kept,
    /// At these loopback ports, a stand-in's, paired for this run only.
    AtPorts { bridge: u16, discovery: u16 },
    /// None: the run leaves the add-in's ports to the app.
    Off,
}

/// The built-in Z1 simulator.
pub enum Simulator {
    /// Run as its settings, kept in this folder (simulator.json), say.
    In(PathBuf),
    /// None: the run leaves its port to the app.
    Off,
}

/// How a run is composed.
pub struct ComposeOptions {
    /// The bundled assets, which model keys such as `models/makera-z1-bed.glb` are relative to.
    pub assets: PathBuf,
    pub host: Host,
    /// Where the Models library, the tool and stock libraries and the device profiles are kept.
    pub library: PathBuf,
    /// Where Home's pictures are kept.
    pub pictures: PathBuf,
    /// Where pcb2gcode's setting (pcb.json) and KiCad's are kept.
    pub pcb: PathBuf,
    pub fusion: Fusion,
    /// OpenSpindle's add-in and the Fusion add-ins folder Install puts it in.
    pub fusion_add_in: Arc<dyn FusionAddInPort>,
    pub simulator: Simulator,
    /// The AI agents: the control channel's state, and installing in AI apps.
    pub agents: Arc<dyn AgentsPort>,
}

impl ComposeOptions {
    /// The app's: everything kept in the data folder, Fusion's pairing with it, and the
    /// simulator as Settings › Z1 Simulator device says.
    pub fn app(assets: PathBuf, host: Host, agents: Arc<dyn AgentsPort>) -> Self {
        let user_data = host.user_data.clone();
        Self {
            assets,
            library: user_data.clone(),
            pictures: user_data.clone(),
            pcb: user_data.clone(),
            fusion: Fusion::Kept,
            fusion_add_in: Arc::new(HostFusionAddIn::for_system(crate::paths::fusion_add_in())),
            simulator: Simulator::In(user_data),
            host,
            agents,
        }
    }

    /// A run kept apart in `folder` (a scratch folder), as the headless session and the drive
    /// example run: everything kept there, the AI agents and Fusion's add-ins folder too
    /// (`scratch_agents`, `scratch_fusion_add_in`), and neither Fusion nor the simulator, whose
    /// ports are the app's.
    pub fn scratch(assets: PathBuf, folder: &Path) -> Self {
        Self {
            assets,
            host: Host::scratch(folder),
            library: folder.to_path_buf(),
            pictures: folder.to_path_buf(),
            pcb: folder.to_path_buf(),
            fusion: Fusion::Off,
            fusion_add_in: scratch_fusion_add_in(folder),
            simulator: Simulator::Off,
            agents: scratch_agents(folder),
        }
    }
}

/// The AI agents on a hub kept in `folder` (a scratch folder): a stand-in openspindle-mcp and
/// Claude Desktop's config folder there, and Claude Code left alone, so installing never reaches
/// the user's own AI apps.
pub fn scratch_agents(folder: &Path) -> Arc<AgentsHub> {
    let _ = std::fs::create_dir_all(folder.join("Claude"));
    let _ = std::fs::write(folder.join("openspindle-mcp"), b"");
    Arc::new(AgentsHub::new(AgentsSetup {
        mcp: folder.join("openspindle-mcp"),
        control_file: folder.join("control.json"),
        claude_desktop_dir: Some(folder.join("Claude")),
        claude_code_disabled: true,
    }))
}

/// OpenSpindle's add-in installed in a Fusion API folder made in `folder` (a scratch folder),
/// `Autodesk Fusion 360/API` there, so Install never reaches the user's own Fusion.
pub fn scratch_fusion_add_in(folder: &Path) -> Arc<HostFusionAddIn> {
    let api = folder.join("Autodesk Fusion 360").join("API");
    let _ = std::fs::create_dir_all(&api);
    Arc::new(HostFusionAddIn::new(crate::paths::fusion_add_in(), Some(api)))
}

/// Stops the simulator when dropped: at quit, once the window has closed.
pub struct SimulatorGuard(Option<Arc<HostSimulator>>);

impl Drop for SimulatorGuard {
    fn drop(&mut self) {
        if let Some(simulator) = &self.0 {
            simulator.shutdown();
        }
    }
}

/// Every service but the three the window makes (`finish`).
pub struct Composed {
    pub workspace: Arc<dyn WorkspaceEngine>,
    pub projects: Arc<dyn ProjectRepository>,
    pub toolpaths: Arc<dyn ToolpathProvider>,
    pub machine: Arc<dyn MachinePort>,
    pub assets: Arc<dyn AssetSource>,
    pub model_store: Arc<dyn ModelStore>,
    pub prefs: Arc<dyn PreferencesStore>,
    pub camera: Arc<dyn CameraPort>,
    pub diagnosis: Arc<dyn MachineDiagnosis>,
    pub console_rules: Arc<dyn ConsoleRules>,
    pub storage: Arc<dyn StoragePort>,
    pub profiles: Arc<dyn ProfilesEngine>,
    pub models: Arc<dyn ModelsPort>,
    pub fusion: Arc<dyn FusionPort>,
    pub fusion_add_in: Arc<dyn FusionAddInPort>,
    pub kicad: Arc<dyn KicadPort>,
    pub pcb: Arc<dyn PcbPort>,
    pub reports: Arc<dyn ReportsPort>,
    pub diagnostics: Arc<dyn DiagnosticsSettings>,
    pub last_device: Arc<dyn LastDevicePort>,
    pub simulator: Arc<dyn SimulatorControl>,
    pub import: Arc<dyn ImportPlanner>,
    pub files: Arc<dyn FilesPort>,
    pub tool_catalogs: Arc<dyn ToolCatalogPort>,
    pub agents: Arc<dyn AgentsPort>,
    pub pictures: Arc<dyn PictureCache>,
}

impl Composed {
    /// The services, with the window's file dialogs, picture renderer and notifications.
    pub fn finish(
        self,
        dialogs: Arc<dyn FileDialogs>,
        picture_renderer: Arc<dyn PictureRenderer>,
        notifications: Arc<dyn Notifications>,
    ) -> Services {
        Services {
            workspace: self.workspace,
            projects: self.projects,
            toolpaths: self.toolpaths,
            machine: self.machine,
            assets: self.assets,
            model_store: self.model_store,
            prefs: self.prefs,
            dialogs,
            camera: self.camera,
            diagnosis: self.diagnosis,
            console_rules: self.console_rules,
            storage: self.storage,
            profiles: self.profiles,
            models: self.models,
            fusion: self.fusion,
            fusion_add_in: self.fusion_add_in,
            kicad: self.kicad,
            pcb: self.pcb,
            reports: self.reports,
            diagnostics: self.diagnostics,
            last_device: self.last_device,
            simulator: self.simulator,
            import: self.import,
            files: self.files,
            tool_catalogs: self.tool_catalogs,
            agents: self.agents,
            pictures: self.pictures,
            picture_renderer,
            notifications,
        }
    }

    /// The services without a window: every dialog cancelled, no pictures drawn and no
    /// notifications shown.
    pub fn headless(self) -> Services {
        self.finish(Arc::new(NoDialogs), Arc::new(NoPictureRenderer), Arc::new(NoNotifications))
    }
}

/// A run's services: the project domain (workspace, project files, toolpaths) and the machine
/// controller with the default firmware, with the host's services and, if the run has it, the
/// built-in simulator, which stops when its guard drops. A controller that does not start fails
/// the run: it never falls back to anything else, and the simulator is not started.
pub fn services(
    runtime: &tokio::runtime::Handle,
    options: ComposeOptions,
) -> Result<(Composed, SimulatorGuard), String> {
    let ComposeOptions {
        assets: assets_root,
        host,
        library,
        pictures,
        pcb,
        fusion,
        fusion_add_in,
        simulator,
        agents,
    } = options;
    let machine =
        MachineAdapter::start(runtime, MachineOptions::new(openspindle_adapters::default_firmware()))
            .map_err(|error| format!("The machine controller did not start: {error}"))?;
    let (guard, simulator): (SimulatorGuard, Arc<dyn SimulatorControl>) = match simulator {
        Simulator::In(folder) => {
            let simulator = openspindle_adapters::host::simulator::launch(runtime, &folder, &assets_root);
            (SimulatorGuard(Some(simulator.clone())), simulator)
        }
        Simulator::Off => (SimulatorGuard(None), Arc::new(NoSimulator::default())),
    };
    let fusion: Arc<dyn FusionPort> = match fusion {
        Fusion::Kept => Arc::new(HostFusion::kept(&host.user_data)),
        Fusion::AtPorts { bridge, discovery } => Arc::new(HostFusion::at_ports(bridge, discovery)),
        Fusion::Off => Arc::new(NoFusion::default()),
    };
    let assets: Arc<dyn AssetSource> = Arc::new(AssetDir::new(assets_root.clone()));
    // One Models library, which saved projects take their models from too.
    let models = HostModels::new(&library);
    let workspace = Arc::new(DomainWorkspace::new(&assets_root).with_models(models.clone()));
    log::info!("Running on the machine controller with the project domain");
    log::info!("Models, tool and stock libraries and machine profiles kept in {}", library.display());
    let composed = Composed {
        workspace: workspace.clone(),
        projects: workspace,
        toolpaths: Arc::new(DomainToolpaths::new()),
        machine: Arc::new(machine),
        model_store: Arc::new(DomainModelStore::new(assets.clone(), models.clone())),
        assets,
        prefs: Arc::new(HostPrefs::new(&host.user_data)),
        camera: Arc::new(MachineCamera::default()),
        diagnosis: Arc::new(DomainDiagnosis),
        console_rules: Arc::new(DomainConsoleRules),
        // The tool and stock libraries and the device profiles, each a file in the library's folder.
        storage: Arc::new(HostStorage::new(&library)),
        profiles: Arc::new(DomainProfiles),
        models: Arc::new(models),
        fusion,
        fusion_add_in,
        kicad: Arc::new(HostKicad::new(&pcb)),
        pcb: Arc::new(HostPcb::new(&pcb)),
        // The host's error reports for as long as the core lives, with the log for Download
        // log and Export Log….
        reports: Arc::new(HostReports::new(host.reports.clone(), host.log.clone())),
        diagnostics: Arc::new(HostDiagnostics::new(host.settings, host.log, host.reports.reporting())),
        last_device: Arc::new(HostLastDevice::new(&host.user_data)),
        simulator,
        import: Arc::new(DomainImport::default()),
        files: Arc::new(HostFiles),
        tool_catalogs: Arc::new(HostToolCatalogs::new(&assets_root)),
        agents,
        pictures: Arc::new(HostPictures::new(&pictures)),
    };
    Ok((composed, guard))
}
