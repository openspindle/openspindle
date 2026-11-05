//! KiCad: a board plotted to the Gerber and Excellon drill files PCB operations take, by the
//! `kicad-cli` of the KiCad the user installed. It runs without a shell, on a copy of the board
//! in a folder of its own that is removed afterwards, bounded in time and output, and stops
//! when cancelled. It only reads the board: the plot settings saved in it are left as they are,
//! and nothing is written beside it.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use tokio_util::sync::CancellationToken;

use crate::pcb::{ProcessError, run_process};

/// Where kicad-cli is looked for, in this order: inside the KiCad app, where KiCad's installer
/// puts it on macOS; the distributions' packages on Linux. Nothing else is searched, not the
/// PATH, of which apps opened from the Dock get only the system's part. On Windows each version
/// installs into a folder of its own under `Program Files\KiCad` ([`windows_installs`]).
#[cfg(target_os = "macos")]
const INSTALLED: [&str; 1] = ["/Applications/KiCad/KiCad.app/Contents/MacOS/kicad-cli"];
#[cfg(all(unix, not(target_os = "macos")))]
const INSTALLED: [&str; 2] = ["/usr/bin/kicad-cli", "/usr/local/bin/kicad-cli"];
#[cfg(not(unix))]
const INSTALLED: [&str; 0] = [];

/// The oldest KiCad whose kicad-cli plots Gerbers and drill files as [`gerber_arguments`] and
/// [`drill_arguments`] ask.
const OLDEST: u32 = 8;

/// The layers plotted, by KiCad's own names: the copper, solder mask and board outline PCB
/// operations are made from.
const LAYERS: &str = "F.Cu,B.Cu,F.Mask,B.Mask,Edge.Cuts";

/// How long each plot may take, and how much kicad-cli may print.
const TIME_LIMIT: Duration = Duration::from_secs(120);
const LOG_LIMIT: usize = 256 * 1024;

/// The largest file a plot is read from: the PCB importer's limit.
const FILE_LIMIT: u64 = 8 * 1024 * 1024;

/// A file the plot made: its name ("board-F_Cu.gbr") and its contents.
#[derive(Clone, PartialEq, Eq)]
pub struct PlottedFile {
    pub name: String,
    pub bytes: Vec<u8>,
}

impl std::fmt::Debug for PlottedFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PlottedFile").field("name", &self.name).field("bytes", &self.bytes.len()).finish()
    }
}

/// What a plot made: the files with something on them, and what the user should know about
/// them, a sentence each.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plot {
    pub files: Vec<PlottedFile>,
    pub notes: Vec<String>,
}

/// Why a board was not plotted.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum KicadError {
    /// No KiCad to plot with: none is installed where it is looked for, or the one there is too
    /// old or does not run.
    #[error("{0}")]
    Unavailable(String),
    /// The file is not a KiCad board this can plot.
    #[error("{0}")]
    Refused(String),
    #[error("{0}")]
    Failed(String),
    #[error("Cancelled.")]
    Cancelled,
}

/// KiCad's kicad-cli, found where KiCad installs it.
pub struct KicadService {
    /// Who the app runs as: the owner of its data folder, which it made.
    owner: Option<u32>,
}

/// A plot's folder, removed when dropped.
struct Work {
    path: PathBuf,
}

impl Drop for Work {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

static WORKS: AtomicU64 = AtomicU64::new(0);

impl KicadService {
    pub fn new(user_data: &Path) -> Self {
        #[cfg(unix)]
        let owner = {
            use std::os::unix::fs::MetadataExt;
            std::fs::metadata(user_data).ok().map(|metadata| metadata.uid())
        };
        #[cfg(not(unix))]
        let owner = {
            let _ = user_data;
            None
        };
        Self { owner }
    }

    /// Plots `board`, a `.kicad_pcb` (or the board of a `.kicad_pro` beside it), as it was
    /// last saved: [`LAYERS`] as Gerber X2 files and every hole in one Excellon file, all
    /// from the board's drill/place file origin. Layers with nothing on them are left out.
    pub async fn plot(&self, board: &Path, cancel: &CancellationToken) -> Result<Plot, KicadError> {
        let board = board_file(board)?;
        let (executable, major) = self.executable(cancel).await?;
        let work = create_work().await?;
        let copy = copy_board(&board, &work.path).await?;
        let output_folder = work.path.join("plot");
        tokio::fs::create_dir(&output_folder).await.map_err(failed)?;
        let output = format!("{}{}", output_folder.display(), std::path::MAIN_SEPARATOR);
        for args in [gerber_arguments(&output, &copy, major), drill_arguments(&output, &copy)] {
            run_process(&executable, &args, None, TIME_LIMIT, LOG_LIMIT, cancel)
                .await
                .map_err(|error| ran(error, cancel))?;
        }
        let files = read_output(&output_folder).await?;
        let mut notes = Vec::new();
        if open_in_kicad(&board) {
            let name = file_name(&board);
            notes.push(format!(
                "KiCad has {name} open: the files are plotted from the board as it was last saved."
            ));
        }
        Ok(Plot { files, notes })
    }

    /// The kicad-cli of an installed KiCad, version 8 or later, and its major version.
    async fn executable(&self, cancel: &CancellationToken) -> Result<(String, u32), KicadError> {
        let mut problem = format!("Install KiCad {OLDEST} or later from kicad.org to import KiCad boards.");
        for candidate in candidates() {
            let Ok(metadata) = std::fs::metadata(&candidate) else { continue };
            if !metadata.is_file() {
                continue;
            }
            let shown = candidate.display().to_string();
            #[cfg(unix)]
            if let Some(reason) = crate::pcb::unusable(&metadata, self.owner) {
                problem = format!("KiCad's kicad-cli at {shown} is not used because {reason}.");
                continue;
            }
            #[cfg(not(unix))]
            let _ = self.owner;
            let args = ["version".to_owned()];
            let reported = run_process(&shown, &args, None, Duration::from_secs(20), 16 * 1024, cancel).await;
            let version = match reported {
                Ok(log) => log.stdout.trim().lines().next().unwrap_or_default().to_owned(),
                Err(_) if cancel.is_cancelled() => return Err(KicadError::Cancelled),
                Err(error) => {
                    problem = format!("Reinstall KiCad. Its kicad-cli at {shown} does not run: {error}");
                    continue;
                }
            };
            match major(&version) {
                Some(major) if major >= OLDEST => return Ok((shown, major)),
                Some(_) => {
                    problem = format!(
                        "KiCad {version} is installed; importing KiCad boards needs KiCad {OLDEST} or later."
                    )
                }
                None => {
                    problem =
                        format!("Reinstall KiCad. Its kicad-cli at {shown} does not report its version.")
                }
            }
        }
        Err(KicadError::Unavailable(problem))
    }
}

/// Where kicad-cli may be, in the order they are tried.
fn candidates() -> Vec<PathBuf> {
    let mut candidates: Vec<PathBuf> = INSTALLED.iter().map(PathBuf::from).collect();
    candidates.extend(windows_installs());
    candidates
}

/// KiCad's installs on Windows, newest version first: `Program Files\KiCad\<version>\bin`.
#[cfg(windows)]
fn windows_installs() -> Vec<PathBuf> {
    let root =
        std::env::var_os("ProgramFiles").map_or_else(|| PathBuf::from(r"C:\Program Files"), PathBuf::from);
    let Ok(entries) = std::fs::read_dir(root.join("KiCad")) else { return Vec::new() };
    let mut versions: Vec<(Vec<u32>, PathBuf)> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let parts: Option<Vec<u32>> = name.split('.').map(|part| part.parse().ok()).collect();
            Some((parts?, entry.path().join("bin").join("kicad-cli.exe")))
        })
        .collect();
    versions.sort_by(|a, b| b.0.cmp(&a.0));
    versions.into_iter().map(|(_, path)| path).collect()
}

#[cfg(not(windows))]
fn windows_installs() -> Vec<PathBuf> {
    Vec::new()
}

/// The major version of what `kicad-cli version` prints ("10.0.3").
fn major(version: &str) -> Option<u32> {
    version.split(['.', '-', ' ']).next()?.parse().ok()
}

fn file_name(path: &Path) -> String {
    path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default()
}

/// The board to plot: `path` itself, a `.kicad_pcb`, or the board of the KiCad project at
/// `path`, which KiCad keeps beside it under the same name.
fn board_file(path: &Path) -> Result<PathBuf, KicadError> {
    let extension = path.extension().map(|extension| extension.to_string_lossy().to_lowercase());
    let board = match extension.as_deref() {
        Some("kicad_pcb") => path.to_path_buf(),
        Some("kicad_pro") => path.with_extension("kicad_pcb"),
        _ => {
            return Err(KicadError::Refused(format!("{} is not a KiCad board.", file_name(path))));
        }
    };
    if !board.is_absolute() {
        return Err(KicadError::Refused("Choose the KiCad board by its full path.".into()));
    }
    match std::fs::metadata(&board) {
        Ok(metadata) if metadata.is_file() => Ok(board),
        _ if board.as_path() != path => {
            Err(KicadError::Refused(format!("The KiCad project {} has no board.", file_name(path))))
        }
        _ => Err(KicadError::Refused(format!("There is no KiCad board at {}.", board.display()))),
    }
}

/// Copies the board, and its project when it has one, into the plot's folder under their own
/// names, and returns the copy's path: kicad-cli writes the project's local settings
/// (`.kicad_prl`) beside a board that has none, so the user's folder is never plotted in.
async fn copy_board(board: &Path, work: &Path) -> Result<PathBuf, KicadError> {
    let copy = work.join(file_name(board));
    tokio::fs::copy(board, &copy)
        .await
        .map_err(|error| KicadError::Failed(format!("{} could not be read: {error}", file_name(board))))?;
    let project = board.with_extension("kicad_pro");
    if project.is_file() {
        tokio::fs::copy(&project, work.join(file_name(&project))).await.map_err(|error| {
            KicadError::Failed(format!("{} could not be read: {error}", file_name(&project)))
        })?;
    }
    Ok(copy)
}

/// Whether KiCad has the board open: it keeps a lock file beside it while it does.
fn open_in_kicad(board: &Path) -> bool {
    board.with_file_name(format!("~{}.lck", file_name(board))).is_file()
}

/// Copper, solder mask and outline as Gerber X2 files named with KiCad's own extension, from
/// the drill/place file origin, so they line up with the drill file. From KiCad 10 on, zones
/// whose fill is out of date are filled again first, as KiCad's own plot dialog does.
fn gerber_arguments(output: &str, board: &Path, major: u32) -> Vec<String> {
    let check_zones = (major >= 10).then(|| "--check-zones".to_owned());
    [
        "pcb",
        "export",
        "gerbers",
        "--output",
        output,
        "--layers",
        LAYERS,
        "--no-protel-ext",
        "--use-drill-file-origin",
    ]
    .into_iter()
    .map(str::to_owned)
    .chain(check_zones)
    .chain([board.display().to_string()])
    .collect()
}

/// Every hole, plated or not, in one Excellon file in millimetres with decimal coordinates,
/// from the drill/place file origin.
fn drill_arguments(output: &str, board: &Path) -> Vec<String> {
    [
        "pcb",
        "export",
        "drill",
        "--output",
        output,
        "--format",
        "excellon",
        "--drill-origin",
        "plot",
        "--excellon-units",
        "mm",
        "--excellon-zeros-format",
        "decimal",
    ]
    .into_iter()
    .map(str::to_owned)
    .chain([board.display().to_string()])
    .collect()
}

/// Why running kicad-cli failed, in the service's words.
fn ran(error: ProcessError, cancel: &CancellationToken) -> KicadError {
    if cancel.is_cancelled() {
        return KicadError::Cancelled;
    }
    match error {
        ProcessError::Start(message) => KicadError::Unavailable(message),
        ProcessError::Run(message) => KicadError::Failed(message),
    }
}

fn failed(error: impl std::fmt::Display) -> KicadError {
    KicadError::Failed(error.to_string())
}

/// The plot's folder, a new one in the temporary folder.
async fn create_work() -> Result<Work, KicadError> {
    let unique = format!(
        "openspindle-kicad-{}-{}-{}",
        std::process::id(),
        crate::fs::now_ms(),
        WORKS.fetch_add(1, Ordering::Relaxed)
    );
    let path = std::env::temp_dir().join(unique);
    tokio::fs::create_dir(&path).await.map_err(failed)?;
    Ok(Work { path })
}

/// The Gerber and drill files in the plot's folder, by name, without those with nothing on
/// them (the job file and drill maps kicad-cli may write are not read).
async fn read_output(folder: &Path) -> Result<Vec<PlottedFile>, KicadError> {
    let mut entries = tokio::fs::read_dir(folder).await.map_err(failed)?;
    let mut files = Vec::new();
    while let Some(entry) = entries.next_entry().await.map_err(failed)? {
        let name = entry.file_name().to_string_lossy().into_owned();
        let lower = name.to_lowercase();
        if !(lower.ends_with(".gbr") || lower.ends_with(".drl")) {
            continue;
        }
        let metadata = tokio::fs::symlink_metadata(entry.path()).await.map_err(failed)?;
        if !metadata.is_file() {
            continue;
        }
        if metadata.len() > FILE_LIMIT {
            return Err(KicadError::Failed(format!("{name} is larger than 8 MiB.")));
        }
        let bytes = tokio::fs::read(entry.path()).await.map_err(failed)?;
        if blank(&String::from_utf8_lossy(&bytes)) {
            continue;
        }
        files.push(PlottedFile { name, bytes });
    }
    files.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(files)
}

/// Whether a plotted file has nothing on it: a Gerber that defines no aperture and fills no
/// region, or a drill file that defines no tool, such as a one-sided board's back copper or a
/// board without holes.
fn blank(content: &str) -> bool {
    let defines_tool = content.lines().any(|line| {
        let line = line.trim();
        line.strip_prefix('T')
            .and_then(|rest| rest.split_once('C'))
            .is_some_and(|(number, _)| !number.is_empty() && number.chars().all(|c| c.is_ascii_digit()))
    });
    !(content.contains("%AD") || content.contains("G36") || defines_tool)
}
