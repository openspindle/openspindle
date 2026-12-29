//! Which PCB input a file is, and the files the inputs accept.

use std::sync::LazyLock;

use super::manifest::{INPUTS, InputId};

/// Suggests roles from literal rules, preserving ambiguous matches: content markers take
/// priority across all inputs, then file name suffixes (case-insensitive).
pub fn match_inputs(name: &str, content: &str) -> Vec<InputId> {
    let content = content.to_lowercase();
    let by_content: Vec<InputId> = INPUTS
        .iter()
        .filter(|input| {
            !input.detect.content_includes_all.is_empty()
                && input.detect.content_includes_all.iter().all(|rule| content.contains(&rule.to_lowercase()))
        })
        .map(|input| input.id)
        .collect();
    if !by_content.is_empty() {
        return by_content;
    }
    let name = name.to_lowercase();
    INPUTS
        .iter()
        .filter(|input| input.detect.suffixes.iter().any(|suffix| name.ends_with(&suffix.to_lowercase())))
        .map(|input| input.id)
        .collect()
}

/// The extensions the inputs accept: Gerber and Excellon drill files.
static EXTENSIONS: LazyLock<Vec<String>> = LazyLock::new(|| {
    let mut extensions: Vec<String> = vec![];
    for input in &INPUTS {
        for extension in input.accept.split(',') {
            let extension = extension.trim().to_lowercase();
            if !extensions.contains(&extension) {
                extensions.push(extension);
            }
        }
    }
    extensions
});

/// File choosers offer only the files the inputs accept.
pub static ACCEPT: LazyLock<String> = LazyLock::new(|| EXTENSIONS.join(","));

/// Whether a file name ends in an extension one of the inputs accepts.
pub fn has_accepted_extension(name: &str) -> bool {
    let lower = name.to_lowercase();
    EXTENSIONS.iter().any(|extension| lower.ends_with(extension.as_str()))
}

pub fn role_label(role: &str) -> &'static str {
    INPUTS.iter().find(|input| input.id.as_str() == role).map_or("PCB", |input| input.label)
}
