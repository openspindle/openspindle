//! The G-code Glossary's and the Open-Source Licenses' view models (P25).

use std::sync::Arc;

use openspindle_ports::{GlossaryEntryOutline, GlossarySupport};

use super::{ActionVm, BadgeVm, EmptyVm, Tone};

/// The G-code glossary: the codes of the selected setup's machine, in their groups' order. The search is the UI's.
#[derive(Clone, Debug, PartialEq)]
pub struct GlossaryVm {
    /// "G-code Glossary".
    pub title: &'static str,
    /// The machine definition's name ("Makera Z1"), for the tooltips of what it does not run.
    pub machine: String,
    /// "Search codes, names and descriptions".
    pub search_placeholder: &'static str,
    pub entries: Arc<[GlossaryEntryOutline]>,
    /// "No codes match".
    pub no_match: EmptyVm,
    /// What leads an entry's words and its example: "Words", "Example".
    pub words_label: &'static str,
    pub example_label: &'static str,
    pub close: ActionVm,
}

impl GlossaryVm {
    /// Whether `entry` holds every word of `query`, in its code, name, words or description,
    /// ignoring case.
    pub fn matches(entry: &GlossaryEntryOutline, query: &str) -> bool {
        let text =
            format!("{} {} {} {}", entry.code, entry.name, entry.words, entry.description).to_lowercase();
        query.to_lowercase().split_whitespace().all(|term| text.contains(term))
    }

    /// The machine's badge (outline), its reason in its tooltip: none for a code it runs.
    pub fn machine_badge(&self, entry: &GlossaryEntryOutline) -> Option<BadgeVm> {
        let (label, reason) = match entry.machine {
            GlossarySupport::Runs => return None,
            GlossarySupport::Ignored => {
                ("Ignored", format!("The {} accepts it and does nothing with it.", self.machine))
            }
            GlossarySupport::Unsupported => ("Unsupported", format!("The {} does not run it.", self.machine)),
        };
        Some(BadgeVm::new(label, Tone::Outline).with_tooltip(reason))
    }
}

/// The Open-Source Licenses dialog: what OpenSpindle bundles and is built from, with their
/// licences. The list itself is the UI's, beside the licence texts it bundles.
#[derive(Clone, Debug, PartialEq)]
pub struct LicensesVm {
    /// "Open-Source Licenses".
    pub title: &'static str,
    pub close: ActionVm,
    /// "Show License" and "Hide License": a license's text on demand.
    pub show: &'static str,
    pub hide: &'static str,
    /// "Icons", "Fonts" and "Rust Crates": what the licenses are of.
    pub icons: &'static str,
    pub fonts: &'static str,
    pub crates: &'static str,
}
