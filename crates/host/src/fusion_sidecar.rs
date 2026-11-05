//! The sidecars OpenSpindle's cascading Autodesk Fusion post writes (integrations/fusion360/
//! OpenSpindleBridge/post/OpenSpindle.cps): OpenSpindle's markers for an NC program, in a fixed
//! folder in Fusion's CAM folder, `OpenSpindle/<document>/<program>.openspindle`, the document by
//! its lineage id and the program by its name, both made fit for a file name (`file_safe`). An
//! NC file dropped or chosen in the app is matched with its sidecar here. Only reads.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// The folder in Fusion's CAM folder the post keeps its sidecars in, a folder per document.
const SIDECAR_FOLDER: &str = "OpenSpindle";
const SIDECAR_EXTENSION: &str = "openspindle";
/// The most a sidecar may be, as the add-in sends one.
const MAX_SIDECAR_BYTES: u64 = 256 * 1024;
/// How much of an NC file is read for the program name it starts with.
const HEAD_BYTES: u64 = 4096;
/// How much earlier than its NC file a sidecar can seem to be written: filesystems keep times a
/// second or two coarse.
const TIME_SLACK: Duration = Duration::from_secs(2);

/// Fusion's CAM folder ("Fusion 360 CAM"), which holds its local post library (Posts): in the
/// user's application data. None where Fusion does not run.
pub fn fusion_cam_folder() -> Option<PathBuf> {
    cam_folder()
}

#[cfg(target_os = "macos")]
fn cam_folder() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(
        PathBuf::from(home)
            .join("Library")
            .join("Application Support")
            .join("Autodesk")
            .join("Fusion 360 CAM"),
    )
}

#[cfg(windows)]
fn cam_folder() -> Option<PathBuf> {
    let roaming = std::env::var_os("APPDATA")?;
    Some(PathBuf::from(roaming).join("Autodesk").join("Fusion 360 CAM"))
}

#[cfg(not(any(target_os = "macos", windows)))]
fn cam_folder() -> Option<PathBuf> {
    None
}

/// A text fit for a file name, as OpenSpindle's post and add-in make it: each run of characters
/// other than ASCII letters, digits, space, ".", "_" and "-" one "_", no space or dot at either
/// end, at most 100 characters, a name Windows reserves for a device taken with "_" before it;
/// `fallback` when nothing remains.
pub fn file_safe(text: &str, fallback: &str) -> String {
    let allowed = |c: char| c.is_ascii_alphanumeric() || matches!(c, ' ' | '.' | '_' | '-');
    let mut safe = String::new();
    let mut in_run = false;
    for c in text.chars() {
        match (allowed(c), in_run) {
            (true, _) => {
                safe.push(c);
                in_run = false;
            }
            (false, false) => {
                safe.push('_');
                in_run = true;
            }
            (false, true) => {}
        }
    }
    let edge = |c: char| matches!(c, ' ' | '.');
    let trimmed: String = safe.trim_matches(edge).chars().take(100).collect();
    let trimmed = trimmed.trim_end_matches(edge);
    if trimmed.is_empty() {
        return fallback.to_owned();
    }
    let lower = trimmed.to_ascii_lowercase();
    let numbered = |prefix: &str| {
        lower
            .strip_prefix(prefix)
            .is_some_and(|rest| rest.len() == 1 && rest.bytes().all(|b| b.is_ascii_digit()))
    };
    if matches!(lower.as_str(), "con" | "prn" | "aux" | "nul") || numbered("com") || numbered("lpt") {
        return format!("_{trimmed}");
    }
    trimmed.to_owned()
}

/// The program name an NC file's first line gives in parentheses, as Makera's Z1 post starts
/// with `(<program name>)`; None for any other first line.
fn named_program(nc: &Path) -> Option<String> {
    let mut head = Vec::new();
    // A file that cannot be read names no program.
    std::fs::File::open(nc).ok()?.take(HEAD_BYTES).read_to_end(&mut head).ok()?;
    let text = String::from_utf8_lossy(&head);
    let first = text.lines().map(str::trim).find(|line| !line.is_empty() && *line != "%")?;
    let name = first.strip_prefix('(')?.strip_suffix(')')?.trim();
    (!name.is_empty()).then(|| name.to_owned())
}

/// The program a sidecar's header names (`;@OPENSPINDLE|SIDECAR|v=1|program=…|…`).
fn header_program(text: &str) -> Option<&str> {
    let header = text.lines().map(str::trim).find(|line| line.starts_with(";@OPENSPINDLE|SIDECAR|"))?;
    header.split('|').find_map(|entry| entry.strip_prefix("program="))
}

/// When a file was last changed; None when that cannot be told.
fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|metadata| metadata.modified()).ok()
}

/// A sidecar's text: at most `MAX_SIDECAR_BYTES` of UTF-8, else None.
fn read_sidecar(path: &Path) -> Option<String> {
    let mut bytes = Vec::new();
    std::fs::File::open(path).ok()?.take(MAX_SIDECAR_BYTES + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > MAX_SIDECAR_BYTES {
        log::warn!("the sidecar {} is too large to read", path.display());
        return None;
    }
    String::from_utf8(bytes).ok()
}

/// The sidecar OpenSpindle's post wrote for the NC file at `nc`: one named after the file, or
/// after the program its first line names, in any document's folder. The first written after the
/// NC file is taken (the post writes it right after the NC); else, for an NC file whose first
/// line names its program, the latest whose header names that program too, such as for a copy of
/// the file made later. Its text, at most `MAX_SIDECAR_BYTES` of UTF-8; None without one.
pub fn sidecar_for(nc: &Path) -> Option<String> {
    let root = fusion_cam_folder()?.join(SIDECAR_FOLDER);
    let documents: Vec<PathBuf> = std::fs::read_dir(&root)
        .ok()?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    let named = named_program(nc);
    let stem = nc.file_stem().and_then(|stem| stem.to_str()).map(str::to_owned);
    let mut files: Vec<String> = stem
        .iter()
        .chain(named.iter())
        .map(|name| format!("{}.{SIDECAR_EXTENSION}", file_safe(name, "program")))
        .collect();
    files.dedup();
    let found: Vec<(PathBuf, SystemTime)> = documents
        .iter()
        .flat_map(|document| files.iter().map(move |file| document.join(file)))
        .filter(|path| path.is_file())
        .filter_map(|path| modified(&path).map(|time| (path, time)))
        .collect();
    let after = modified(nc).map(|time| time.checked_sub(TIME_SLACK).unwrap_or(time));
    let written_after =
        after.and_then(|after| found.iter().filter(|(_, time)| *time >= after).min_by_key(|(_, time)| *time));
    let text = match (written_after, named) {
        (Some((path, _)), _) => read_sidecar(path).map(|text| (path, text)),
        (None, Some(named)) => {
            let mut earlier: Vec<&(PathBuf, SystemTime)> = found.iter().collect();
            earlier.sort_by_key(|(_, time)| std::cmp::Reverse(*time));
            earlier.into_iter().find_map(|(path, _)| {
                let text = read_sidecar(path)?;
                (header_program(&text) == Some(named.as_str())).then_some((path, text))
            })
        }
        (None, None) => None,
    };
    let (path, text) = text?;
    log::info!("{} is read with the sidecar {}", nc.display(), path.display());
    Some(text)
}
