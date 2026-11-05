//! Autodesk Fusion's names: a component's name with what Fusion adds to it taken off, as models
//! are found by (`fusion_key`).

use openspindle_domain::models::naming::model_key;
use openspindle_nc::numbers::trim_space;

/// A model's name without what Autodesk Fusion adds to a component's: its number for each occurrence
/// ("Jig:1"), its copy number ("Jig (1)") and its version ("Jig v9", as Fusion names a
/// component of another design), in any order and together ("Jig v26 (1)").
pub fn model_name(name: &str) -> &str {
    let mut name = trim_space(name);
    while let Some(shorter) = without_fusion_suffix(name) {
        name = shorter;
    }
    name
}

/// `name` without one of Autodesk Fusion's suffixes at its end, trimmed; None without one.
fn without_fusion_suffix(name: &str) -> Option<&str> {
    fn digits(text: &str) -> &str {
        text.trim_end_matches(|character: char| character.is_ascii_digit())
    }
    // "Jig (1)".
    if let Some(open) = name.strip_suffix(')').map(digits)
        && open.len() + 1 < name.len()
        && let Some(rest) = open.strip_suffix(" (")
    {
        return Some(trim_space(rest)).filter(|rest| !rest.is_empty());
    }
    let numbered = digits(name);
    if numbered.len() == name.len() {
        return None;
    }
    // "Jig:1", then "Jig v9".
    let rest = numbered.strip_suffix(':').or_else(|| numbered.strip_suffix(" v"))?;
    Some(trim_space(rest)).filter(|rest| !rest.is_empty())
}

/// What a model a Fusion name names is found by: the model's key (`model_key`) of the name
/// without Fusion's suffixes (`model_name`).
pub fn fusion_key(name: &str) -> String {
    model_key(model_name(name))
}
