//! The Models dialog's view model.

use openspindle_ports::SetupId;

use super::{ActionVm, AlertVm, EmptyVm, HomeCardVm, LoadingVm, SelectFieldVm};

/// The Models library: the machines and fixtures; adding and removing them; for a setup, adding
/// its fixtures to it.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelsVm {
    /// "Models", or "Add Model".
    pub title: String,
    /// The setup the dialog adds to, where it was opened for one.
    pub setup: Option<SetupId>,
    /// "All", "Machines", "Fixtures": each lists those, the one listed shown.
    pub filter: SelectFieldVm,
    /// "Add Models…", in the header, taken while models are being added.
    pub add: ActionVm,
    /// "Adding vise.step…" while a file is: beside Add Models…, which stays in view.
    pub progress: Option<LoadingVm>,
    /// The library while it is first listed, in place of its models.
    pub loading: Option<LoadingVm>,
    /// "2 files could not be added", one line per file.
    pub failures: Option<AlertVm>,
    /// Why the library could not be listed.
    pub error: Option<AlertVm>,
    /// "No models" for an empty library; "No machines" for an empty filter.
    pub empty: Option<EmptyVm>,
    /// Its tiles, as Home's Models has them: choosing one opens its document, or, for a setup,
    /// adds it to the setup. Copy to My Models for a model that comes with the app and Delete
    /// (which asks first) for the user's own, on hover and in its right-click menu.
    pub models: Vec<HomeCardVm>,
    pub close: ActionVm,
}
