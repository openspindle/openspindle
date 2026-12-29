//! The file kinds the app opens and saves and how a file of a kind is read.

use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::fs::{missing, modified_ms};
use crate::text::{has_control_character, sha256_hex, utf16_length};

const MIB: u64 = 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FileKind {
    Project,
    Program,
    ToolLibrary,
    Recovery,
    Trace,
    Log,
    Pcb,
}

pub struct FileKindSpec {
    pub title: &'static str,
    /// Extensions accepted when opening or dropping a file.
    pub extensions: &'static [&'static str],
    /// Extensions a saved file may use; the first is the default.
    pub save_extensions: &'static [&'static str],
    /// Saved files hold bytes, such as a zip archive, rather than text.
    pub binary: bool,
    pub max_bytes: u64,
}

impl FileKind {
    pub fn spec(self) -> &'static FileKindSpec {
        match self {
            Self::Project => &FileKindSpec {
                title: "STEP-NC project",
                extensions: &["stpnc", "step", "stp", "p21"],
                save_extensions: &["stpnc"],
                binary: false,
                max_bytes: 100 * MIB,
            },
            Self::Program => &FileKindSpec {
                title: "NC program",
                extensions: &["nc", "cnc", "gcode", "tap", "ngc"],
                save_extensions: &["nc", "cnc"],
                binary: false,
                max_bytes: 20 * MIB,
            },
            Self::ToolLibrary => &FileKindSpec {
                title: "Tool library",
                extensions: &["zip", "json", "tools"],
                save_extensions: &["zip"],
                binary: true,
                max_bytes: 256 * MIB,
            },
            Self::Recovery => &FileKindSpec {
                title: "Recovery copy",
                extensions: &["json"],
                save_extensions: &["json"],
                binary: false,
                max_bytes: 512 * MIB,
            },
            Self::Trace => &FileKindSpec {
                title: "Protocol trace",
                extensions: &["txt"],
                save_extensions: &["txt"],
                binary: false,
                max_bytes: 32 * MIB,
            },
            Self::Log => &FileKindSpec {
                title: "Log",
                extensions: &["log"],
                save_extensions: &["log"],
                binary: false,
                max_bytes: 32 * MIB,
            },
            Self::Pcb => &FileKindSpec {
                title: "PCB file",
                extensions: &["gbr", "ger", "gtl", "gbl", "gts", "gbs", "gko", "gm1", "drl", "xln", "txt"],
                save_extensions: &["gbr"],
                binary: false,
                max_bytes: 8 * MIB,
            },
        }
    }
}

/// `/\.([a-z0-9]+)$/i`, lowercased; empty for none.
pub fn extension_of(name: &str) -> String {
    let Some((_, extension)) = name.rsplit_once('.') else { return String::new() };
    if extension.is_empty() || !extension.bytes().all(|byte| byte.is_ascii_alphanumeric()) {
        return String::new();
    }
    extension.to_ascii_lowercase()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    Open,
    Save,
}

pub fn has_file_extension(kind: FileKind, name: &str, purpose: Purpose) -> bool {
    let spec = kind.spec();
    let allowed = if purpose == Purpose::Open { spec.extensions } else { spec.save_extensions };
    allowed.contains(&extension_of(name).as_str())
}

fn listed(extensions: &[&str], separator: &str) -> String {
    extensions.iter().map(|extension| format!(".{extension}")).collect::<Vec<_>>().join(separator)
}

/// `fileNameError`: a bare, safe file name, of a save extension of the kind.
pub fn file_name_error(kind: FileKind, name: &str) -> Option<String> {
    let mut characters = name.chars();
    let first_ok = characters.next().is_some_and(|first| !matches!(first, '.' | '/' | '\\' | ':'));
    let rest_ok = characters.all(|character| !matches!(character, '/' | '\\' | ':'));
    let safe = utf16_length(name) <= 200
        && first_ok
        && rest_ok
        && !has_control_character(name)
        && has_file_extension(kind, name, Purpose::Save);
    (!safe).then(|| format!("Choose a safe {} file name.", listed(kind.spec().save_extensions, " or ")))
}

/// `fileContentsError`: text without NUL characters, within the kind's limit.
pub fn file_contents_error(kind: FileKind, contents: &str) -> Option<String> {
    let spec = kind.spec();
    let title = spec.title.to_lowercase();
    if contents.trim().is_empty() || contents.contains('\0') {
        return Some(format!("The {title} must contain text without NUL characters."));
    }
    if contents.len() as u64 > spec.max_bytes {
        return Some(format!("The {title} exceeds the {} MB limit.", spec.max_bytes / MIB));
    }
    None
}

/// What a save may write: text for a text kind, bytes for a binary one, within its limit.
pub enum SaveContents<'a> {
    Text(&'a str),
    Bytes(&'a [u8]),
}

pub fn save_contents_error(kind: FileKind, contents: &SaveContents<'_>) -> Option<String> {
    let spec = kind.spec();
    let title = spec.title.to_lowercase();
    match contents {
        SaveContents::Text(_) if spec.binary => Some(format!("The {title} is saved as bytes, not text.")),
        SaveContents::Text(text) => file_contents_error(kind, text),
        SaveContents::Bytes(_) if !spec.binary => Some(format!("The {title} is saved as text, not bytes.")),
        SaveContents::Bytes([]) => Some(format!("The {title} is empty.")),
        SaveContents::Bytes(bytes) if bytes.len() as u64 > spec.max_bytes => {
            Some(format!("The {title} exceeds the {} MB limit.", spec.max_bytes / MIB))
        }
        SaveContents::Bytes(_) => None,
    }
}

/// A file read as the app opens it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenedFile {
    pub file_name: String,
    pub contents: String,
}

fn base_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

/// `readKindFile`: a file within the kind's size limit, of UTF-8 text the kind accepts. The
/// error says why not; an `io::Error` for a file that is not there.
pub fn read_kind_file(kind: FileKind, path: &Path) -> Result<OpenedFile, ReadError> {
    let spec = kind.spec();
    let file_name = base_name(path);
    let info = fs::metadata(path)?;
    if !info.is_file() {
        return Err(ReadError::Refused(format!("{file_name} is not a file.")));
    }
    if info.len() > spec.max_bytes {
        return Err(ReadError::Refused(format!("{file_name} exceeds the file size limit.")));
    }
    let contents = String::from_utf8(fs::read(path)?)
        .map_err(|_| ReadError::Refused(format!("{file_name} is not valid UTF-8 text.")))?;
    validate_opened_file(kind, &file_name, &contents).map_err(ReadError::Refused)?;
    Ok(OpenedFile { file_name, contents })
}

/// `validateOpenedFile`: a file of the kind's extensions and contents.
pub fn validate_opened_file(kind: FileKind, file_name: &str, contents: &str) -> Result<(), String> {
    if !has_file_extension(kind, file_name, Purpose::Open) {
        return Err(format!("Choose a {} file.", listed(kind.spec().extensions, ", ")));
    }
    match file_contents_error(kind, contents) {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ReadError {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Refused(String),
}

/// A linked file read again, with when it was last modified.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkedFileRead {
    pub file_name: String,
    pub contents: String,
    pub modified_at: f64,
}

/// A linked file as it is on disk.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum LinkedFileStatus {
    #[serde(rename_all = "camelCase")]
    Found {
        sha256: String,
        modified_at: f64,
    },
    Missing,
    Unreadable {
        reason: String,
    },
}

/// Only an absolute path of the kind's extensions is read: the page asks only for files the
/// user chose, and gets no other file read this way.
pub fn linked_path_error(kind: FileKind, path: &str) -> Option<String> {
    let allowed = Path::new(path).is_absolute() && has_file_extension(kind, path, Purpose::Open);
    (!allowed).then(|| format!("Only {} files can be linked.", kind.spec().title))
}

pub fn read_linked(kind: FileKind, path: &Path) -> Result<LinkedFileRead, ReadError> {
    let modified_at = modified_ms(&fs::metadata(path)?);
    let OpenedFile { file_name, contents } = read_kind_file(kind, path)?;
    Ok(LinkedFileRead { file_name, contents, modified_at })
}

pub fn linked_status(kind: FileKind, path: &Path) -> LinkedFileStatus {
    match read_linked(kind, path) {
        Ok(read) => LinkedFileStatus::Found {
            sha256: sha256_hex(read.contents.as_bytes()),
            modified_at: read.modified_at,
        },
        Err(ReadError::Io(error)) if missing(&error) => LinkedFileStatus::Missing,
        Err(error) => LinkedFileStatus::Unreadable { reason: error.to_string() },
    }
}
