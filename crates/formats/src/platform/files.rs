//! The files the app opens and saves: the one registry of file
//! kinds every host shares, the checks on file names and contents, and the file messages that
//! cross the platform port.

use openspindle_machine_contract::Invalid;
use openspindle_machine_contract::primitives::{has_control_character, utf8_byte_length, utf16_length};
use openspindle_nc::numbers::trim_space;
use serde::{Deserialize, Serialize};

const MIB: usize = 1024 * 1024;

/// What the app knows about one kind of file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileKindSpec {
    pub title: &'static str,
    /// Extensions accepted when opening or dropping a file.
    pub extensions: &'static [&'static str],
    /// Extensions a saved file may use; the first is the default.
    pub save_extensions: &'static [&'static str],
    /// Saved files hold bytes, such as a zip archive, rather than text.
    pub binary: bool,
    pub max_bytes: usize,
    pub mime: &'static str,
}

/// The registry, one spec per kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileKinds {
    pub project: FileKindSpec,
    pub program: FileKindSpec,
    /// OpenSpindle saves a tool library as a zip archive of its JSON and the tools' photos and
    /// 3D models; it opens those, its JSON and Autodesk Fusion's JSON and
    /// .tools. Hundreds of MB, not the 13 GB of 10,000 tools with the largest photo and model:
    /// an import holds the file, what it unpacks to and the files as data URLs in memory at once.
    pub tool_library: FileKindSpec,
    /// A copy of stored app data that could not be restored.
    pub recovery: FileKindSpec,
    /// The recent protocol exchange with the machine (Help › Export Protocol Trace).
    pub trace: FileKindSpec,
    /// The app's log (Help › Export Log, or Download log in the error dialog).
    pub log: FileKindSpec,
    /// A Gerber or Excellon drill file a PCB operation keeps (the PCB inputs' extensions).
    pub pcb: FileKindSpec,
}

/// The single registry for every file the app opens or saves, shared by all hosts.
pub const FILE_KINDS: FileKinds = FileKinds {
    project: FileKindSpec {
        title: "STEP-NC project",
        extensions: &["stpnc", "step", "stp", "p21"],
        save_extensions: &["stpnc"],
        binary: false,
        max_bytes: 100 * MIB,
        mime: "application/step",
    },
    program: FileKindSpec {
        title: "NC program",
        extensions: &["nc", "cnc", "gcode", "tap", "ngc"],
        save_extensions: &["nc", "cnc"],
        binary: false,
        max_bytes: 20 * MIB,
        mime: "text/plain",
    },
    tool_library: FileKindSpec {
        title: "Tool library",
        extensions: &["zip", "json", "tools"],
        save_extensions: &["zip"],
        binary: true,
        max_bytes: 256 * MIB,
        mime: "application/zip",
    },
    recovery: FileKindSpec {
        title: "Recovery copy",
        extensions: &["json"],
        save_extensions: &["json"],
        binary: false,
        max_bytes: 512 * MIB,
        mime: "application/json",
    },
    trace: FileKindSpec {
        title: "Protocol trace",
        extensions: &["txt"],
        save_extensions: &["txt"],
        binary: false,
        max_bytes: 32 * MIB,
        mime: "text/plain",
    },
    log: FileKindSpec {
        title: "Log",
        extensions: &["log"],
        save_extensions: &["log"],
        binary: false,
        max_bytes: 32 * MIB,
        mime: "text/plain",
    },
    pcb: FileKindSpec {
        title: "PCB file",
        extensions: &["gbr", "ger", "gtl", "gbl", "gts", "gbs", "gko", "gm1", "drl", "xln", "txt"],
        save_extensions: &["gbr"],
        binary: false,
        max_bytes: 8 * MIB,
        mime: "text/plain",
    },
};

/// A kind of file (`FileKindSchema`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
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

impl FileKind {
    /// Its spec in `FILE_KINDS`.
    pub const fn spec(self) -> &'static FileKindSpec {
        match self {
            Self::Project => &FILE_KINDS.project,
            Self::Program => &FILE_KINDS.program,
            Self::ToolLibrary => &FILE_KINDS.tool_library,
            Self::Recovery => &FILE_KINDS.recovery,
            Self::Trace => &FILE_KINDS.trace,
            Self::Log => &FILE_KINDS.log,
            Self::Pcb => &FILE_KINDS.pcb,
        }
    }
}

/// Whether a file is being opened or saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FilePurpose {
    #[default]
    Open,
    Save,
}

/// The extension of a name, lower case: the letters and digits after its last dot; empty for
/// none.
fn extension_of(name: &str) -> String {
    match name.rsplit_once('.') {
        Some((_, extension))
            if !extension.is_empty() && extension.bytes().all(|byte| byte.is_ascii_alphanumeric()) =>
        {
            extension.to_ascii_lowercase()
        }
        _ => String::new(),
    }
}

/// Whether a name has an extension the kind takes for `purpose`.
pub fn has_file_extension(kind: FileKind, name: &str, purpose: FilePurpose) -> bool {
    let spec = kind.spec();
    let allowed = match purpose {
        FilePurpose::Open => spec.extensions,
        FilePurpose::Save => spec.save_extensions,
    };
    allowed.contains(&extension_of(name).as_str())
}

/// `^[^./\\:][^/\\:]*$`: a name that starts with no dot and holds no separators.
fn is_bare_name(name: &str) -> bool {
    let mut characters = name.chars();
    characters.next().is_some_and(|first| !matches!(first, '.' | '/' | '\\' | ':'))
        && characters.all(|character| !matches!(character, '/' | '\\' | ':'))
}

/// A list of extensions as messages name them: ".nc or .cnc".
fn listed(extensions: &[&str], separator: &str) -> String {
    extensions.iter().map(|extension| format!(".{extension}")).collect::<Vec<_>>().join(separator)
}

/// A bare, safe file name: no path separators, no leading dot, no control characters.
pub fn file_name_error(kind: FileKind, name: &str) -> Option<String> {
    let spec = kind.spec();
    if utf16_length(name) > 200
        || !is_bare_name(name)
        || has_control_character(name)
        || !has_file_extension(kind, name, FilePurpose::Save)
    {
        return Some(format!("Choose a safe {} file name.", listed(spec.save_extensions, " or ")));
    }
    None
}

/// Why a text file's contents are not a file of the kind: blank, with NUL characters, or over
/// its size limit.
pub fn file_contents_error(kind: FileKind, contents: &str) -> Option<String> {
    let spec = kind.spec();
    let title = spec.title.to_lowercase();
    if trim_space(contents).is_empty() || contents.contains('\0') {
        return Some(format!("The {title} must contain text without NUL characters."));
    }
    if utf8_byte_length(contents) > spec.max_bytes {
        return Some(format!("The {title} exceeds the {} MB limit.", spec.max_bytes / MIB));
    }
    None
}

/// The text up to `limit` UTF-16 units; a character the limit would split is left out.
fn utf16_prefix(text: &str, limit: usize) -> &str {
    let mut length = 0;
    for (index, character) in text.char_indices() {
        length += character.len_utf16();
        if length > limit {
            return &text[..index];
        }
    }
    text
}

/// Derives a safe save name from any label, falling back to the kind's default.
pub fn suggested_file_name(kind: FileKind, label: &str, fallback_stem: &str) -> String {
    let spec = kind.spec();
    let default_extension = spec.save_extensions.first().copied().unwrap_or("");
    let extension = if has_file_extension(kind, label, FilePurpose::Save) {
        extension_of(label)
    } else {
        default_extension.to_owned()
    };
    let without_extension = match label.rsplit_once('.') {
        Some((stem, extension))
            if !extension.is_empty() && extension.bytes().all(|byte| byte.is_ascii_alphanumeric()) =>
        {
            stem
        }
        _ => label,
    };
    let separated: String = without_extension
        .chars()
        .map(|character| if matches!(character, '\\' | '/' | ':') { '-' } else { character })
        .collect();
    let stem = utf16_prefix(trim_space(separated.trim_start_matches('.')), 180);
    let candidate = format!("{}.{extension}", if stem.is_empty() { fallback_stem } else { stem });
    if file_name_error(kind, &candidate).is_none() {
        candidate
    } else {
        format!("{fallback_stem}.{default_extension}")
    }
}

/// Fails unless `ok`.
fn check(ok: bool, message: &str) -> Result<(), Invalid> {
    if ok { Ok(()) } else { Err(Invalid::new(message)) }
}

/// A file name the port takes: 1 to 1024 characters.
fn validate_file_name(name: &str) -> Result<(), Invalid> {
    check((1..=1024).contains(&utf16_length(name)), "Use a file name of 1 to 1024 characters.")
}

/// A request to open a file of a kind (`OpenFileRequestSchema`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OpenFileRequest {
    pub kind: FileKind,
}

/// What opening a file came to (`OpenFileResultSchema`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
pub enum OpenFileResult {
    Opened { file_name: String, contents: String },
    Canceled,
}

impl OpenFileResult {
    pub fn validate(&self) -> Result<(), Invalid> {
        match self {
            Self::Opened { file_name, .. } => validate_file_name(file_name),
            Self::Canceled => Ok(()),
        }
    }
}

/// A file of a kind where it was loaded from on disk: an absolute path the user chose.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LinkedFileRequest {
    pub kind: FileKind,
    pub path: String,
}

impl LinkedFileRequest {
    pub fn validate(&self) -> Result<(), Invalid> {
        check((1..=4096).contains(&utf16_length(&self.path)), "Use a path of 1 to 4096 characters.")
    }
}

/// SHA-256 of a file's text as the app reads it, hex: the same text has the same hash.
fn is_sha256(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// A linked file as it is on disk: its text's hash and when it was last modified (ms since the
/// epoch); missing where nothing is there any more; unreadable, saying why, where it no longer
/// is a file of its kind.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
pub enum LinkedFileStatus {
    Found { sha256: String, modified_at: f64 },
    Missing,
    Unreadable { reason: String },
}

impl LinkedFileStatus {
    pub fn validate(&self) -> Result<(), Invalid> {
        match self {
            Self::Found { sha256, modified_at } => {
                check(is_sha256(sha256), "Invalid SHA-256 hash.")?;
                check(*modified_at >= 0.0, "Use a time of 0 or later.")
            }
            Self::Missing => Ok(()),
            Self::Unreadable { reason } => {
                check(utf16_length(reason) <= 2000, "Use a reason of at most 2000 characters.")
            }
        }
    }
}

/// A linked file read again: its name and text, and when it was last modified.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LinkedFileRead {
    pub file_name: String,
    pub contents: String,
    pub modified_at: f64,
}

impl LinkedFileRead {
    pub fn validate(&self) -> Result<(), Invalid> {
        validate_file_name(&self.file_name)?;
        check(self.modified_at >= 0.0, "Use a time of 0 or later.")
    }
}

/// At most this many files the system hands the app at once are opened.
pub const MAX_OPENED_FILES: usize = 100;

/// The kinds of file the system may ask the app to open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum OpenedFileKind {
    Program,
    Project,
}

/// A file the system asked the app to open, read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OpenedFile {
    pub kind: OpenedFileKind,
    pub file_name: String,
    pub contents: String,
}

/// A file the system asked the app to open that could not be read, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OpenedFileProblem {
    pub file_name: String,
    pub message: String,
}

/// Files the system asked the app to open (Finder's Open With, a double-click, a drop on the
/// Dock icon), read: NC programs and projects, which the workspace takes as it takes dropped
/// files, and those that could not be read, with why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OpenedFiles {
    pub files: Vec<OpenedFile>,
    pub problems: Vec<OpenedFileProblem>,
}

impl OpenedFiles {
    pub fn validate(&self) -> Result<(), Invalid> {
        check(self.files.len() <= MAX_OPENED_FILES, "Too many files.")?;
        check(self.problems.len() <= MAX_OPENED_FILES, "Too many problems.")?;
        self.files.iter().try_for_each(|file| validate_file_name(&file.file_name))?;
        self.problems.iter().try_for_each(|problem| validate_file_name(&problem.file_name))
    }
}

/// What a save writes: text for a text kind, bytes for a binary one. Bytes cross the port as
/// bytes, never as base64 text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SaveContents {
    Text(String),
    Bytes(Vec<u8>),
}

/// What a save may write: text for a text kind, bytes for a binary one, within its limit.
fn save_contents_error(kind: FileKind, contents: &SaveContents) -> Option<String> {
    let spec = kind.spec();
    let title = spec.title.to_lowercase();
    match contents {
        SaveContents::Text(_) if spec.binary => Some(format!("The {title} is saved as bytes, not text.")),
        SaveContents::Text(text) => file_contents_error(kind, text),
        SaveContents::Bytes(_) if !spec.binary => Some(format!("The {title} is saved as text, not bytes.")),
        SaveContents::Bytes(bytes) if bytes.is_empty() => Some(format!("The {title} is empty.")),
        SaveContents::Bytes(bytes) if bytes.len() > spec.max_bytes => {
            Some(format!("The {title} exceeds the {} MB limit.", spec.max_bytes / MIB))
        }
        SaveContents::Bytes(_) => None,
    }
}

/// A request to save a file (`SaveFileRequestSchema`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SaveFileRequest {
    pub kind: FileKind,
    pub suggested_name: String,
    /// Text, or bytes for a binary kind.
    pub contents: SaveContents,
}

impl SaveFileRequest {
    /// The schema's checks; the name's error before the contents'.
    pub fn validate(&self) -> Result<(), Invalid> {
        check((1..=200).contains(&utf16_length(&self.suggested_name)), "Use a name of 1 to 200 characters.")?;
        if let Some(error) = file_name_error(self.kind, &self.suggested_name) {
            return Err(Invalid::new(error));
        }
        match save_contents_error(self.kind, &self.contents) {
            Some(error) => Err(Invalid::new(error)),
            None => Ok(()),
        }
    }
}

/// Whether a save went through.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SaveStatus {
    Saved,
    Canceled,
}

/// What a save came to (`SaveFileResultSchema`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SaveFileResult {
    pub status: SaveStatus,
    pub file_name: String,
}

/// An opened or dropped file's name and text, as it reads for the kind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedFile {
    pub file_name: String,
    pub contents: String,
}

/// Reads and validates an opened or dropped file's text for the given kind.
pub fn validate_opened_file(
    kind: FileKind,
    file_name: &str,
    contents: &str,
) -> Result<ValidatedFile, String> {
    if !has_file_extension(kind, file_name, FilePurpose::Open) {
        return Err(format!("Choose a {} file.", listed(kind.spec().extensions, ", ")));
    }
    if let Some(error) = file_contents_error(kind, contents) {
        return Err(error);
    }
    Ok(ValidatedFile { file_name: file_name.to_owned(), contents: contents.to_owned() })
}
