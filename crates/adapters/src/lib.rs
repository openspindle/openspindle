//! The anti-corruption layer: the other session's crates behind the app's ports. Only this
//! crate (and the composition root) reaches them, so their changes stay here and in present.
//!
//! - [`MachineAdapter`]: the machine controller (`openspindle-machine`) as `MachinePort`.
//! - [`DomainWorkspace`]: the workspace domain and the project file as `WorkspaceEngine` and
//!   `ProjectRepository`; [`DomainToolpaths`]: the domain's compiler as `ToolpathProvider`.
//! - `edit`: the ports' `Edit`s as the domain's `WorkspaceCommand`s, one file per area.
//! - [`host`]: the host services as the ports' host traits; [`MachineCamera`],
//!   [`DomainDiagnosis`] and [`DomainImport`]: the camera, diagnosis and import ports.
//! - [`default_firmware`] and [`MachineOptions`]: what the root starts the adapter with.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::todo)]

pub mod camera;
pub mod console_rules;
mod definition;
pub mod diagnosis;
mod diagnostics;
mod edit;
pub mod host;
pub mod import;
mod import_placement;
mod inspection;
mod interactive;
pub mod machine;
mod machine_program;
mod new_setup;
mod origin;
mod outline;
mod outline_assembly;
mod outline_nodes;
mod probe_anchor;
mod probe_preview;
pub mod run;
mod strategy_scene;
pub mod toolpaths;
pub mod workspace;

pub use camera::MachineCamera;
pub use console_rules::DomainConsoleRules;
pub use diagnosis::DomainDiagnosis;
pub use import::DomainImport;
pub use machine::MachineAdapter;
pub use openspindle_machine::core::handle::MachineOptions;
pub use openspindle_machine::firmware::adapter::FirmwareAdapter;
pub use toolpaths::DomainToolpaths;
pub use workspace::{DomainDoc, DomainWorkspace};

/// The controller's default firmware adapter, so the composition root builds
/// `MachineOptions::new(default_firmware())` without naming a vendor or depending on
/// `openspindle-machine` itself.
pub fn default_firmware() -> &'static dyn FirmwareAdapter {
    openspindle_machine::firmware::default_firmware()
}
