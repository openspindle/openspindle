//! `cargo xtask bundle`: the installable app, packaged by cargo-packager (docs/releasing.md).
//!
//! On macOS it builds the app for Apple silicon and for Intel, joins each binary's two builds with
//! lipo and packages the universal binaries as OpenSpindle.app and its DMG, in
//! target/universal-apple-darwin/release. On Windows it packages the x64 build as the NSIS
//! installer, in target/release. Beside the app's executable goes openspindle-mcp, the MCP server
//! that the Agents panel installs into MCP clients: in Contents/MacOS, or in the install folder.
//!
//! The packager's settings are `[package.metadata.packager]` in apps/openspindle/Cargo.toml. This
//! task hands them to `cargo packager --config` with the version, the binaries and their folder, and
//! APPLE_SIGNING_IDENTITY's certificate, which cargo-packager reads only from its settings. With
//! no identity the Mac app is signed ad-hoc, for this Mac, and not notarized.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};

use crate::{cargo, root, run};

const APP: &str = "openspindle";
/// The binaries the bundle carries, each its package's only one: the app first, as the main one.
const BINARIES: [&str; 2] = [APP, "openspindle-mcp"];
const MAC_TARGETS: [&str; 2] = ["aarch64-apple-darwin", "x86_64-apple-darwin"];
const MAC_UNIVERSAL: &str = "universal-apple-darwin";
/// The oldest macOS the app runs on: the bundle's minimum-system-version, which the build must
/// match.
const MAC_DEPLOYMENT_TARGET: &str = "11.0";
/// codesign's identity for an ad-hoc signature, which runs on this Mac only.
const AD_HOC: &str = "-";

/// The app's package, as `cargo metadata` reports it.
struct Package {
    version: String,
    settings: Value,
    target_dir: PathBuf,
}

pub fn bundle() -> bool {
    let Some(mut package) = package() else { return false };
    if cfg!(any(target_os = "macos", windows)) {
        let stage = package.target_dir.join("bundle-z1-simulator");
        let mut node = Command::new("node");
        node.arg(root().join("tools/z1-simulator/package.mjs")).arg(&stage);
        if !run(&mut node) {
            eprintln!("bundle: cannot prepare the Z1 simulator with Node.js 22.18+ and npm");
            return false;
        }
        let Some(resources) = package.settings["resources"].as_array_mut() else {
            eprintln!("bundle: missing packager resources");
            return false;
        };
        resources.push(json!({ "src": stage, "target": "tools/z1-simulator" }));
    }
    if cfg!(target_os = "macos") {
        return mac(package);
    }
    if cfg!(windows) {
        return windows(package);
    }
    eprintln!("bundle: the app is packaged on macOS and on Windows only");
    false
}

fn mac(package: Package) -> bool {
    for target in MAC_TARGETS {
        let mut build = build();
        build.args(["--target", target]).env("MACOSX_DEPLOYMENT_TARGET", MAC_DEPLOYMENT_TARGET);
        if !run(&mut build) {
            return false;
        }
    }
    let folder = package.target_dir.join(MAC_UNIVERSAL).join("release");
    if let Err(error) = std::fs::create_dir_all(&folder) {
        eprintln!("bundle: cannot create {}: {error}", folder.display());
        return false;
    }
    for binary in BINARIES {
        let mut lipo = Command::new("lipo");
        lipo.arg("-create").arg("-output").arg(folder.join(binary));
        for target in MAC_TARGETS {
            lipo.arg(package.target_dir.join(target).join("release").join(binary));
        }
        if !run(&mut lipo) {
            return false;
        }
    }
    let identity = std::env::var("APPLE_SIGNING_IDENTITY").ok().filter(|identity| !identity.is_empty());
    let identity = identity.unwrap_or_else(|| {
        eprintln!("bundle: APPLE_SIGNING_IDENTITY is not set, so the app is signed ad-hoc and not notarized");
        AD_HOC.into()
    });
    let mut settings = settings(package.settings, &package.version, &folder, &["app", "dmg"]);
    // Names the DMG OpenSpindle_<version>_universal.dmg.
    settings["target-triple"] = json!(MAC_UNIVERSAL);
    settings["macos"]["signing-identity"] = json!(identity);
    packager(&settings)
}

fn windows(package: Package) -> bool {
    if !run(&mut build()) {
        return false;
    }
    let folder = package.target_dir.join("release");
    packager(&settings(package.settings, &package.version, &folder, &["nsis"]))
}

/// The release build of the bundle's binaries.
fn build() -> Command {
    let mut build = cargo();
    build.args(["build", "--release", "--locked"]);
    for binary in BINARIES {
        build.args(["-p", binary]);
    }
    build
}

/// The packager's settings from Cargo.toml, with what this build adds.
fn settings(mut settings: Value, version: &str, folder: &Path, formats: &[&str]) -> Value {
    settings["version"] = json!(version);
    settings["out-dir"] = json!(folder);
    settings["binaries-dir"] = json!(folder);
    let binaries: Vec<Value> =
        BINARIES.iter().map(|binary| json!({ "path": binary, "main": *binary == APP })).collect();
    settings["binaries"] = json!(binaries);
    settings["formats"] = json!(formats);
    settings
}

/// Runs cargo-packager in apps/openspindle, which the settings' paths are relative to.
fn packager(settings: &Value) -> bool {
    let mut packager = cargo();
    packager.args(["packager", "--config", &settings.to_string()]).current_dir(root().join("apps").join(APP));
    if run(&mut packager) {
        return true;
    }
    eprintln!("bundle: cargo-packager failed; `cargo install cargo-packager --locked` installs it");
    false
}

fn package() -> Option<Package> {
    let output = match cargo().args(["metadata", "--format-version", "1", "--no-deps"]).output() {
        Ok(output) if output.status.success() => output.stdout,
        Ok(output) => {
            eprintln!("bundle: cargo metadata failed: {}", String::from_utf8_lossy(&output.stderr));
            return None;
        }
        Err(error) => {
            eprintln!("bundle: cannot run cargo metadata: {error}");
            return None;
        }
    };
    let metadata: Value = match serde_json::from_slice(&output) {
        Ok(metadata) => metadata,
        Err(error) => {
            eprintln!("bundle: cargo metadata's output is not JSON: {error}");
            return None;
        }
    };
    let packages = metadata["packages"].as_array().map(Vec::as_slice).unwrap_or_default();
    let Some(app) = packages.iter().find(|package| package["name"] == APP) else {
        eprintln!("bundle: the workspace has no {APP} package");
        return None;
    };
    let settings = &app["metadata"]["packager"];
    let (Some(version), true, Some(target_dir)) =
        (app["version"].as_str(), settings.is_object(), metadata["target_directory"].as_str())
    else {
        eprintln!("bundle: {APP} has no version or no [package.metadata.packager]");
        return None;
    };
    Some(Package {
        version: version.to_owned(),
        settings: settings.clone(),
        target_dir: PathBuf::from(target_dir),
    })
}
