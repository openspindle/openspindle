//! OpenSpindle's Autodesk Fusion add-in (integrations/fusion360/OpenSpindleBridge) in the folder
//! Fusion loads add-ins from: where that folder is, whether the add-in there is the one that comes
//! with the app, and copying it there. Only `install` writes, and only in Fusion's add-ins folder.
//!
//! Fusion's folders keep the name "Autodesk Fusion 360" on disk; the app never renames them.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// The add-in's folder, as the app carries it and as Fusion's add-ins folder has it.
pub const ADD_IN: &str = "OpenSpindleBridge";
/// Fusion's add-ins folder, in its API folder.
const ADD_INS: &str = "AddIns";
/// The copy being written, beside the add-in, until it is complete.
const NEW: &str = ".OpenSpindleBridge.openspindle-new";
/// The add-in that was there, beside it, while the new one takes its place.
const OLD: &str = ".OpenSpindleBridge.openspindle-old";

/// What others write in the add-in's folder, never part of the add-in: Python's compiled
/// modules once Fusion runs it, Fusion's Edit's editor settings, and the Finder's and
/// Explorer's folder files. They are neither compared nor copied.
const NOT_THE_ADD_IN: [&str; 4] = ["__pycache__", ".vscode", ".DS_Store", "Thumbs.db"];

/// Fusion's API folder, which its `AddIns` folder is in: `~/Library/Application Support/Autodesk/
/// Autodesk Fusion 360/API` on macOS, `%APPDATA%\Autodesk\Autodesk Fusion 360\API` on Windows,
/// None elsewhere (Fusion runs on those two).
pub fn fusion_api_dir() -> Option<PathBuf> {
    let variable = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from);
    let api = |base: PathBuf| base.join("Autodesk").join("Autodesk Fusion 360").join("API");
    if cfg!(target_os = "macos") {
        return Some(api(variable("HOME")?.join("Library").join("Application Support")));
    }
    if cfg!(windows) {
        return Some(api(variable("APPDATA")?));
    }
    None
}

/// Where the add-in goes in Fusion's API folder `api`.
pub fn installed_path(api: &Path) -> PathBuf {
    api.join(ADD_INS).join(ADD_IN)
}

/// Whether the folders `a` and `b` hold the same files, byte for byte, by the same relative
/// paths (what others write in them aside). Folders without files count as nothing.
pub fn same_files(a: &Path, b: &Path) -> io::Result<bool> {
    let (mut in_a, mut in_b) = (Vec::new(), Vec::new());
    files(a, Path::new(""), &mut in_a)?;
    files(b, Path::new(""), &mut in_b)?;
    in_a.sort();
    in_b.sort();
    if in_a != in_b {
        return Ok(false);
    }
    for relative in &in_a {
        if fs::read(a.join(relative))? != fs::read(b.join(relative))? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// The files under `root`'s `relative` folder, by their paths relative to `root`.
fn files(root: &Path, relative: &Path, found: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(root.join(relative))? {
        let entry = entry?;
        let name = entry.file_name();
        if NOT_THE_ADD_IN.iter().any(|skipped| name == *skipped) {
            continue;
        }
        let path = relative.join(&name);
        let kind = fs::metadata(entry.path())?;
        match kind.is_dir() {
            true => files(root, &path, found)?,
            false => found.push(path),
        }
    }
    Ok(())
}

/// Copies the add-in `bundled` into Fusion's API folder `api` as `AddIns/OpenSpindleBridge`,
/// making `AddIns` if it is not there. The copy is written whole beside it, then takes the old
/// one's place, which goes: a copy that fails leaves the old one as it was.
pub fn install(bundled: &Path, api: &Path) -> io::Result<()> {
    let add_ins = api.join(ADD_INS);
    fs::create_dir_all(&add_ins)?;
    let target = add_ins.join(ADD_IN);
    let new = add_ins.join(NEW);
    let old = add_ins.join(OLD);
    remove(&new)?;
    remove(&old)?;
    if let Err(error) = copy(bundled, &new) {
        let _ = remove(&new);
        return Err(error);
    }
    let had_one = target.exists();
    if had_one && let Err(error) = fs::rename(&target, &old) {
        let _ = remove(&new);
        return Err(error);
    }
    if let Err(error) = fs::rename(&new, &target) {
        if had_one {
            let _ = fs::rename(&old, &target);
        }
        let _ = remove(&new);
        return Err(error);
    }
    remove(&old)
}

/// The folder `from` copied to `to`, which must not be there, without what others wrote in it.
fn copy(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let name = entry.file_name();
        if NOT_THE_ADD_IN.iter().any(|skipped| name == *skipped) {
            continue;
        }
        let kind = fs::metadata(entry.path())?;
        match kind.is_dir() {
            true => copy(&entry.path(), &to.join(&name))?,
            false => {
                fs::copy(entry.path(), to.join(&name))?;
            }
        }
    }
    Ok(())
}

/// Removes the folder `path` and all in it, if it is there.
fn remove(path: &Path) -> io::Result<()> {
    match fs::remove_dir_all(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        done => done,
    }
}
