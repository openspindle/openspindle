//! Crate layering (architecture §1): each of our crates depends only on the internal crates its
//! row allows, which all sit on lower layers. Only the UI layers use egui, eframe, winit, rfd or muda;
//! only the viewer uses wgpu; only app, adapters and the app start a tokio runtime.
//! The other session's crates (host, rpc, domain…) are theirs to layer among themselves; they
//! use none of ours and no UI or GL crate, and of ours only adapters reach them (and the app,
//! for host's AppLog, and present, for nc's number texts).

use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;

use serde_json::Value;

/// (crate, layer, the internal crates it may depend on)
const TABLE: &[(&str, u8, &[&str])] = &[
    ("openspindle-mesh", 0, &[]),
    ("openspindle-scene", 0, &["openspindle-mesh"]),
    ("openspindle-ports", 0, &[]),
    (
        "openspindle-app",
        2,
        &["openspindle-ports", "openspindle-rules", "openspindle-mesh", "openspindle-scene"],
    ),
    // The anti-corruption layer: the ports, and every crate of the other session (FOREIGN).
    (
        "openspindle-adapters",
        2,
        &[
            "openspindle-ports",
            "openspindle-machine-contract",
            "openspindle-rules",
            "openspindle-nc",
            "openspindle-reasons",
            "openspindle-domain",
            "openspindle-formats",
            "openspindle-cad",
            "openspindle-machine",
            "openspindle-host",
            "openspindle-rpc",
        ],
    ),
    // What clients call, and the app's control channel (its rpc use is in EXCEPTIONS).
    ("openspindle-control", 3, &["openspindle-app", "openspindle-ports"]),
    // What agents and scripts call: the core headless, on the app's composition (its lib).
    ("openspindle-automation", 6, &["openspindle", "openspindle-control", "openspindle-app"]),
    // An MCP server over stdio, on the automation session or the app's control channel.
    ("openspindle-mcp", 7, &["openspindle-automation", "openspindle-control", "openspindle-app"]),
    (
        "openspindle-present",
        3,
        // nc: the number texts (`openspindle_nc::numbers`) every number is written with.
        &["openspindle-app", "openspindle-mesh", "openspindle-scene", "openspindle-ports", "openspindle-nc"],
    ),
    ("openspindle-viewer", 3, &["openspindle-mesh", "openspindle-scene"]),
    // The pictures the app keeps: present's scenes drawn by the viewer, behind the ports' renderer.
    (
        "openspindle-pictures",
        4,
        &["openspindle-ports", "openspindle-present", "openspindle-scene", "openspindle-viewer"],
    ),
    (
        "openspindle-ui",
        4,
        &[
            "openspindle-present",
            "openspindle-app",
            "openspindle-ports",
            "openspindle-mesh",
            "openspindle-scene",
            "openspindle-viewer",
        ],
    ),
    (
        "openspindle",
        5,
        &[
            "openspindle-scene",
            "openspindle-ports",
            "openspindle-app",
            "openspindle-adapters",
            "openspindle-present",
            "openspindle-pictures",
            "openspindle-viewer",
            "openspindle-ui",
            "openspindle-host",
            "openspindle-control",
        ],
    ),
];

/// Named exceptions to the table: (crate, dependency, why). Each is agreed with the session
/// that owns the dependency; none makes a layer's reach general.
const EXCEPTIONS: &[(&str, &str, &str)] = &[
    (
        "openspindle-control",
        "openspindle-rpc",
        "the control channel serves rpc's protocol over its own transport (agreed with the rpc owner)",
    ),
    (
        "openspindle-ports",
        "openspindle-domain",
        "the composition's types (models, uses, relations, frames) are the ports' vocabulary, re-exported \
         in project::composition rather than copied (composition audit §3, T7)",
    ),
    (
        "openspindle-ports",
        "openspindle-reasons",
        "why a request is refused, and what is wrong with a parameter, are the reasons crate's, \
         re-exported in ports rather than copied, for present to word (architecture review P-7)",
    ),
    (
        "openspindle-ports",
        "openspindle-machine-contract",
        "the machine port's DTOs are the contract's, re-exported in ports::machine rather than \
         mirrored (architecture review S-11)",
    ),
];

/// The other session's crates (layer 1). Keep in step with the adapters row.
const FOREIGN: &[&str] = &[
    "openspindle-machine-contract",
    "openspindle-rules",
    "openspindle-nc",
    "openspindle-reasons",
    "openspindle-domain",
    "openspindle-formats",
    "openspindle-cad",
    "openspindle-machine",
    "openspindle-host",
    "openspindle-rpc",
];

/// Window and UI toolkit crates, and the crates allowed to use them.
const UI_CRATES: &[&str] =
    &["egui", "eframe", "egui_glow", "egui-wgpu", "egui-winit", "winit", "rfd", "muda"];
const UI_USERS: &[&str] = &["openspindle-ui", "openspindle"];

const GPU_CRATES: &[&str] = &["wgpu"];
const GPU_USERS: &[&str] = &["openspindle-viewer"];

/// Test harnesses: the root app never depends on them, and neither does any crate below L4.
const HARNESSES: &[&str] = &["openspindle-automation"];

/// tokio features that bring a runtime, and the crates allowed to enable them.
const RUNTIME_FEATURES: &[&str] = &["rt", "rt-multi-thread", "full", "test-util"];
const RUNTIME_USERS: &[&str] = &[
    "openspindle-app",
    "openspindle-adapters",
    "openspindle-control",
    "openspindle-automation",
    "openspindle",
];

pub fn check(root: &Path) -> bool {
    let metadata = match metadata(root) {
        Ok(metadata) => metadata,
        Err(problem) => {
            eprintln!("layers: {problem}");
            return false;
        }
    };
    let table: BTreeMap<&str, (u8, &[&str])> =
        TABLE.iter().map(|(name, layer, allowed)| (*name, (*layer, *allowed))).collect();
    let mut problems = Vec::new();
    for package in metadata["packages"].as_array().into_iter().flatten() {
        let name = package["name"].as_str().unwrap_or_default();
        let dependencies = package["dependencies"].as_array().into_iter().flatten();
        let dependencies: Vec<&Value> =
            dependencies.filter(|dependency| dependency["kind"].as_str() != Some("dev")).collect();
        if name == "xtask" {
            continue;
        }
        if FOREIGN.contains(&name) {
            for dependency in dependencies {
                let dep = dependency["name"].as_str().unwrap_or_default();
                if table.contains_key(dep) || UI_CRATES.contains(&dep) || GPU_CRATES.contains(&dep) {
                    problems.push(format!("{name} (the other session's) may not depend on {dep}"));
                }
            }
            continue;
        }
        let Some(&(layer, allowed)) = table.get(name) else {
            problems.push(format!(
                "{name} is unknown: add it to TABLE (ours) or FOREIGN (the other session's) in \
                 xtask/src/layers.rs"
            ));
            continue;
        };
        for dependency in dependencies {
            let dep = dependency["name"].as_str().unwrap_or_default();
            let internal = dep.starts_with("openspindle");
            let foreign = FOREIGN.contains(&dep);
            let excepted = EXCEPTIONS.iter().any(|(user, used, _)| *user == name && *used == dep);
            if internal && !allowed.contains(&dep) && !excepted {
                let why = match table.get(dep) {
                    Some(&(dep_layer, _)) if dep_layer >= layer => format!("L{dep_layer}, not below"),
                    _ if foreign => "the other session's crate; only adapters reach those".to_owned(),
                    _ => "not in its row of the table".to_owned(),
                };
                problems.push(format!("{name} (L{layer}) may not depend on {dep} ({why})"));
            }
            if HARNESSES.contains(&dep) && (name == "openspindle" || layer < 4) {
                problems.push(format!("{name} (L{layer}) may not depend on {dep}: it is a test harness"));
            }
            if UI_CRATES.contains(&dep) && !UI_USERS.contains(&name) {
                problems.push(format!("{name} (L{layer}) may not depend on the UI crate {dep}"));
            }
            if GPU_CRATES.contains(&dep) && !GPU_USERS.contains(&name) {
                problems.push(format!("{name} (L{layer}) may not depend on {dep}: only the viewer draws"));
            }
            if dep == "tokio" && !RUNTIME_USERS.contains(&name) {
                let features = dependency["features"].as_array().into_iter().flatten();
                let runtime: Vec<&str> =
                    features.filter_map(Value::as_str).filter(|f| RUNTIME_FEATURES.contains(f)).collect();
                if !runtime.is_empty() {
                    problems.push(format!(
                        "{name} (L{layer}) may not enable tokio's runtime ({}); a crate that needs \
                         only channels declares tokio itself with features = [\"sync\"]",
                        runtime.join(", ")
                    ));
                }
            }
        }
    }
    for problem in &problems {
        eprintln!("layers: {problem}");
    }
    if problems.is_empty() {
        eprintln!("layers: ok");
    }
    problems.is_empty()
}

/// The workspace's packages as `cargo metadata` reports them, with inherited dependencies
/// already resolved to their features.
fn metadata(root: &Path) -> Result<Value, String> {
    let output = Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()))
        .args(["metadata", "--format-version", "1", "--no-deps"])
        .current_dir(root)
        .output()
        .map_err(|error| format!("cargo metadata did not run: {error}"))?;
    if !output.status.success() {
        return Err(format!("cargo metadata failed: {}", String::from_utf8_lossy(&output.stderr).trim()));
    }
    serde_json::from_slice(&output.stdout).map_err(|error| format!("cargo metadata's output: {error}"))
}
