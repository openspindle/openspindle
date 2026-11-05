//! How models are found by name, and how repeated occurrences of one are told apart. Everything that
//! matches a model by its name (a fixture a program names, a design sent, a setup's copy of a
//! library model) goes through `model_key`; an importer takes off what its software adds to names
//! first.

use std::collections::HashMap;

use openspindle_nc::block::is_space;

use openspindle_nc::numbers::trim_space;

/// What a model is found by: its name, trimmed, whatever its case and spacing. Two models of the
/// same key are the same model.
pub fn model_key(name: &str) -> String {
    let mut key = String::new();
    let mut space = false;
    for character in trim_space(name).chars() {
        if is_space(character) {
            if !space {
                key.push(' ');
            }
            space = true;
        } else {
            key.push(character);
            space = false;
        }
    }
    key.to_lowercase()
}

/// The names occurrences of models are shown by, in order: each its model's name, a repeated one
/// numbered from its second (Clamp, Clamp 2).
pub fn numbered_names<'a>(names: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut counts: HashMap<&str, usize> = HashMap::new();
    names
        .into_iter()
        .map(|name| {
            let count = counts.entry(name).or_insert(0);
            *count += 1;
            if *count > 1 { format!("{name} {count}") } else { name.to_owned() }
        })
        .collect()
}
