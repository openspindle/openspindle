//! Tools made and compared: a type's comparison key, a probe's profile, new and duplicated
//! tools, presets and holders with unique ids.

use openspindle_nc::block::is_space;
use std::collections::HashSet;

use super::*;

/// A tool type compared loosely: "Bull-Nose_End Mill" and "bull nose end mill" are one type.
pub fn tool_kind_key(kind: &str) -> String {
    let mut key = String::with_capacity(kind.len());
    let mut gap = false;
    for character in kind.to_lowercase().chars() {
        if character == '-' || character == '_' || is_space(character) {
            if !gap {
                key.push(' ');
            }
            gap = true;
        } else {
            key.push(character);
            gap = false;
        }
    }
    key.trim_matches(is_space).to_string()
}

/// Whether a tool is a probe.
pub fn is_probe(tool: &Tool) -> bool {
    tool.kind == ToolKind::Probe
}

/// The profile a tool of a type starts with: a probe touches along Z only and carries no
/// pointer, which any touch probe can do; any other tool has none.
pub fn default_probe_profile(kind: &ToolKind) -> Option<ProbeProfile> {
    (*kind == ToolKind::Probe).then_some(ProbeProfile { touch: ProbeTouch::Z, pointer: false })
}

/// A probe's profile; None for any other tool, and for a probe of unknown profile.
pub fn probe_profile(tool: &Tool) -> Option<&ProbeProfile> {
    if is_probe(tool) { tool.probe.as_ref() } else { None }
}

/// `preferred`, or the first of `preferred-2`, `preferred-3`, … that `used` does not hold; it
/// holds the id then.
pub fn unique_id(preferred: &str, used: &mut HashSet<String>) -> String {
    let mut id = preferred.to_string();
    let mut suffix = 2;
    while used.contains(&id) {
        id = format!("{preferred}-{suffix}");
        suffix += 1;
    }
    used.insert(id.clone());
    id
}

/// A preset with nothing known about it yet, with an id none of `existing` has.
pub fn create_preset(existing: &[CuttingPreset]) -> CuttingPreset {
    let mut used = existing.iter().map(|preset| preset.id.clone()).collect();
    CuttingPreset {
        id: unique_id("preset", &mut used),
        name: "Untitled Preset".to_string(),
        ..CuttingPreset::default()
    }
}

/// A holder with nothing known about it yet.
pub fn create_holder() -> ToolHolder {
    ToolHolder::default()
}

/// A flat end mill with nothing known about it yet, with an id none of `existing` has.
pub fn create_tool(existing: &[Tool]) -> Tool {
    let mut used = existing.iter().map(|tool| tool.id.clone()).collect();
    Tool {
        schema_version: TOOL_SCHEMA_VERSION,
        id: unique_id("tool", &mut used),
        name: "Untitled Tool".to_string(),
        kind: ToolKind::FlatEndMill,
        diameter: None,
        flutes: None,
        probe: None,
        vendor: None,
        product_id: None,
        product_link: None,
        vendor_description: None,
        material: None,
        grade: None,
        coating: None,
        notes: None,
        image: None,
        model: None,
        geometry: ToolGeometry::default(),
        holder: None,
        shaft: ToolShaft::default(),
        presets: vec![],
        post_process: ToolPostProcess::default(),
        source: None,
    }
}

/// A copy of a tool, named as one, with an id neither it nor any of `existing` has.
pub fn duplicate_tool(tool: &Tool, existing: &[Tool]) -> Tool {
    let mut duplicate = tool.clone();
    let mut used: HashSet<String> = existing.iter().map(|item| item.id.clone()).collect();
    used.insert(tool.id.clone());
    duplicate.id = unique_id(&tool.id, &mut used);
    duplicate.name = format!("{} copy", tool.name);
    duplicate
}
