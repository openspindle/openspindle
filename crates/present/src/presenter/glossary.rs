//! The G-code Glossary and the Open-Source Licenses (P25).

use openspindle_app::AppState;

use super::close;
use crate::vm::{EmptyVm, GlossaryVm, LicensesVm};

pub(super) fn dialog(state: &AppState) -> GlossaryVm {
    let outline = &state.workspace.outline;
    let plate_kit = outline
        .selected
        .as_ref()
        .and_then(|id| outline.setup(id))
        .and_then(|plate| plate.definition.as_ref());
    let kit = plate_kit.and_then(|id| outline.definitions.iter().find(|kit| &kit.id == id));
    GlossaryVm {
        title: "G-code Glossary",
        machine: kit.map_or_else(String::new, |kit| kit.name.clone()),
        search_placeholder: "Search codes, names and descriptions",
        entries: kit.map(|kit| kit.glossary.clone()).unwrap_or_default(),
        no_match: EmptyVm::new("No codes match"),
        words_label: "Words",
        example_label: "Example",
        close: close(state),
    }
}

pub(super) fn licenses_dialog(state: &AppState) -> LicensesVm {
    LicensesVm {
        title: "Open-Source Licenses",
        close: close(state),
        show: "Show License",
        hide: "Hide License",
        icons: "Icons",
        fonts: "Fonts",
        crates: "Rust Crates",
    }
}
