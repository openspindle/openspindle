//! The pictures in the data folder (`<user data>/pictures`): a folder per source, named by the
//! SHA-256 of what it is of, holding `source` (the project's path, the design's id, or the
//! model's) and the picture of its latest version as `<stamp>.png` and `<stamp>-dark.png`. A
//! project's stamp is its file's change time and size, a design's when it changed in Fusion, a
//! model's its id's digest: a picture is made once per change (once per model), and keeping one
//! drops the source's older ones.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::fs::{missing, modified_ms, now_ms, write_atomic};
use crate::text::sha256_hex;

/// How long a design's or a model's picture is kept after it was last kept: neither is seen to
/// go. A model's still in use is drawn again after.
const DESIGN_KEPT: Duration = Duration::from_secs(90 * 24 * 60 * 60);
const SOURCE: &str = "source";
const PROJECT: &str = "project-";
const DESIGN: &str = "design-";
const MODEL: &str = "model-";
/// How model pictures are drawn, in their stamps: a new look draws the kept ones again.
const MODEL_LOOK: &str = "colours";

/// What a picture is of.
#[derive(Debug, Clone, Copy)]
pub enum Source<'a> {
    Project(&'a Path),
    /// A Fusion design's id, when it last changed (ms since the epoch), and the pixels it is
    /// drawn at when it is open in Fusion.
    Design {
        id: &'a str,
        updated_at: u64,
        size: Option<[u32; 2]>,
    },
    /// A model, by what tells its content apart.
    Model {
        id: &'a str,
    },
}

/// What the store has of a source as it is now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    Kept {
        stamp: String,
        light: Vec<u8>,
        dark: Option<Vec<u8>>,
    },
    Missing {
        stamp: String,
    },
    /// A project file no longer there.
    Gone,
}

pub struct PictureStore {
    root: PathBuf,
}

impl PictureStore {
    pub fn new(user_data: &Path) -> Self {
        Self { root: user_data.join("pictures") }
    }

    /// The source's folder, and what its `source` file says.
    fn folder(&self, source: Source<'_>) -> (PathBuf, String) {
        let (kind, name) = match source {
            Source::Project(path) => (PROJECT, path.to_string_lossy().into_owned()),
            Source::Design { id, .. } => (DESIGN, id.to_owned()),
            Source::Model { id } => (MODEL, id.to_owned()),
        };
        let hash = sha256_hex(name.as_bytes());
        (self.root.join(format!("{kind}{}", &hash[..32])), name)
    }

    /// The source's version: None for a project file no longer there. A model's is its id and
    /// how its pictures are drawn (`MODEL_LOOK`).
    fn stamp(source: Source<'_>) -> io::Result<Option<String>> {
        match source {
            Source::Project(path) => match fs::metadata(path) {
                Ok(metadata) if metadata.is_file() => {
                    Ok(Some(format!("{}-{}", modified_ms(&metadata) as u64, metadata.len())))
                }
                Ok(_) => Ok(None),
                Err(error) if missing(&error) => Ok(None),
                Err(error) => Err(error),
            },
            Source::Design { updated_at, size: None, .. } => Ok(Some(updated_at.to_string())),
            Source::Design { updated_at, size: Some([width, height]), .. } => {
                Ok(Some(format!("{updated_at}-{width}x{height}")))
            }
            Source::Model { id } => Ok(Some(format!("{}-{MODEL_LOOK}", &sha256_hex(id.as_bytes())[..32]))),
        }
    }

    pub fn lookup(&self, source: Source<'_>) -> io::Result<Found> {
        let Some(stamp) = Self::stamp(source)? else { return Ok(Found::Gone) };
        let (folder, _) = self.folder(source);
        let light = match fs::read(folder.join(format!("{stamp}.png"))) {
            Ok(light) => light,
            Err(error) if missing(&error) => return Ok(Found::Missing { stamp }),
            Err(error) => return Err(error),
        };
        let dark = match fs::read(folder.join(format!("{stamp}-dark.png"))) {
            Ok(dark) => Some(dark),
            Err(error) if missing(&error) => None,
            Err(error) => return Err(error),
        };
        Ok(Found::Kept { stamp, light, dark })
    }

    /// Keeps the picture of the source's version `stamp` (from `lookup`), and drops its others.
    pub fn keep(&self, source: Source<'_>, stamp: &str, light: &[u8], dark: Option<&[u8]>) -> io::Result<()> {
        if stamp.is_empty() || !stamp.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-') {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a picture's stamp"));
        }
        let (folder, name) = self.folder(source);
        fs::create_dir_all(&folder)?;
        write_atomic(&folder.join(SOURCE), name.as_bytes())?;
        let (light_name, dark_name) = (format!("{stamp}.png"), format!("{stamp}-dark.png"));
        write_atomic(&folder.join(&light_name), light)?;
        match dark {
            Some(dark) => write_atomic(&folder.join(&dark_name), dark)?,
            None => remove_file(&folder.join(&dark_name))?,
        }
        for entry in fs::read_dir(&folder)? {
            let entry = entry?;
            let file = entry.file_name();
            let file = file.to_string_lossy();
            if file != SOURCE && file != light_name && file != dark_name && !file.starts_with('.') {
                remove_file(&entry.path())?;
            }
        }
        Ok(())
    }

    /// Drops the folders of project files that are gone, and of designs kept long ago.
    pub fn prune(&self) -> io::Result<()> {
        let entries = match fs::read_dir(&self.root) {
            Ok(entries) => entries,
            Err(error) if missing(&error) => return Ok(()),
            Err(error) => return Err(error),
        };
        let now = now_ms();
        for entry in entries {
            let entry = entry?;
            let folder = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            let gone = gone(&folder, &name, now);
            if gone && entry.file_type()?.is_dir() {
                fs::remove_dir_all(&folder)?;
            }
        }
        Ok(())
    }
}

/// Whether a folder's source is gone: a project file no longer there, or a design or a model kept
/// long ago.
fn gone(folder: &Path, name: &str, now: u64) -> bool {
    if name.starts_with(PROJECT) {
        return match fs::read_to_string(folder.join(SOURCE)) {
            Ok(path) => !Path::new(&path).is_file(),
            Err(error) => missing(&error),
        };
    }
    if !name.starts_with(DESIGN) && !name.starts_with(MODEL) {
        return false;
    }
    match fs::metadata(folder.join(SOURCE)) {
        Ok(metadata) => now.saturating_sub(modified_ms(&metadata) as u64) > DESIGN_KEPT.as_millis() as u64,
        Err(error) => missing(&error),
    }
}

/// Removes a file, if it is there.
fn remove_file(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if !missing(&error) => Err(error),
        _ => Ok(()),
    }
}
