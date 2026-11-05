//! Converting Gerber and Excellon files with pcb2gcode: the inputs in a folder of their own,
//! pcb2gcode run there once per job the request takes, its output read, checked and headed, and
//! the folder removed. What the jobs are and what is made of their output is
//! `openspindle_domain::pcb::convert`.

use openspindle_reasons::ParamIssue;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use openspindle_domain::pcb::convert::{
    InputError, build_arguments, conversion_warnings, conversions, drill_output_name, expected_outputs,
    files_for_job, input_filename, produced_program, program_order, validate_request,
};
use openspindle_domain::pcb::manifest::{InputId, LIMITS};
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use tokio_util::sync::CancellationToken;

use crate::pcb::{PcbService, ProcessError, run_process};

/// A program a conversion made: its name ("front.nc", "drill-1-holes.nc") and its NC.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ConvertedProgram {
    pub name: String,
    pub source: String,
}

/// What a conversion made, as the service returned it: the programs, in front, back, mask,
/// holes, outline order, and what to tell the user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ConvertResult {
    pub programs: Vec<ConvertedProgram>,
    pub warnings: Vec<String>,
}

/// Why a conversion made nothing.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum PcbError {
    #[error("Generation cancelled.")]
    Cancelled,
    /// The request, or what pcb2gcode made of it, is not one the converter takes; `slots` are
    /// the tool slots of a program that used more than one.
    #[error("{message}")]
    Input { message: String, slots: Option<Vec<String>> },
    /// A parameter's value is not one the converter takes.
    #[error("{0:?}")]
    Parameter(ParamIssue),
    /// pcb2gcode is not set up, or did not start.
    #[error("{0}")]
    Unavailable(String),
    #[error("{0}")]
    Failed(String),
}

impl From<InputError> for PcbError {
    fn from(error: InputError) -> Self {
        match error {
            InputError::Invalid { message, slots } => Self::Input { message, slots },
            InputError::Parameter(issue) => Self::Parameter(issue),
        }
    }
}

fn failed(message: impl Into<String>) -> PcbError {
    PcbError::Failed(message.into())
}

fn sha256_hex(text: &str) -> String {
    Sha256::digest(text.as_bytes()).iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The last `count` UTF-16 units of `text`, as JS `slice(-count)` gives them.
fn last_units(text: &str, count: usize) -> String {
    let mut units = 0;
    let mut start = text.len();
    for (index, character) in text.char_indices().rev() {
        units += character.len_utf16();
        if units > count {
            break;
        }
        start = index;
    }
    text[start..].to_owned()
}

/// A folder of a conversion's own, removed when dropped.
struct Work {
    path: PathBuf,
}

impl Drop for Work {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

static WORKS: AtomicU64 = AtomicU64::new(0);

/// Makes the conversion's folder and writes its inputs there, each a new file.
async fn create_work(files: &[(String, &str)]) -> Result<Work, PcbError> {
    let unique = format!(
        "openspindle-pcb-{}-{}-{}",
        std::process::id(),
        crate::fs::now_ms(),
        WORKS.fetch_add(1, Ordering::Relaxed)
    );
    let path = std::env::temp_dir().join(unique);
    tokio::fs::create_dir(&path).await.map_err(|error| failed(error.to_string()))?;
    let work = Work { path };
    for (name, content) in files {
        let file =
            tokio::fs::OpenOptions::new().write(true).create_new(true).open(work.path.join(name)).await;
        let mut file = file.map_err(|error| failed(error.to_string()))?;
        tokio::io::AsyncWriteExt::write_all(&mut file, content.as_bytes())
            .await
            .map_err(|error| failed(error.to_string()))?;
    }
    Ok(work)
}

/// An output file: its name, whether it is a plain file, and its size.
struct Listed {
    name: String,
    file: bool,
    size: u64,
}

async fn list_output(output: &Path) -> Result<Vec<Listed>, PcbError> {
    let mut entries = tokio::fs::read_dir(output).await.map_err(|error| failed(error.to_string()))?;
    let mut listed = vec![];
    while let Some(entry) = entries.next_entry().await.map_err(|error| failed(error.to_string()))? {
        let metadata =
            tokio::fs::symlink_metadata(entry.path()).await.map_err(|error| failed(error.to_string()))?;
        listed.push(Listed {
            name: entry.file_name().to_string_lossy().into_owned(),
            file: metadata.is_file() && !metadata.file_type().is_symlink(),
            size: metadata.len(),
        });
    }
    listed.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(listed)
}

fn is_svg(content: &str) -> bool {
    content.match_indices("<svg").any(|(index, _)| {
        content[index + 4..].chars().next().is_some_and(|next| next == '>' || next.is_whitespace())
    })
}

impl PcbService {
    /// Converts Gerber/Excellon files with pcb2gcode as the app did, one conversion at a
    /// time: `request` is the version 1 generator request. It runs on the caller's runtime and
    /// stops, killing pcb2gcode, when `cancel` is cancelled or the chosen pcb2gcode changes.
    pub async fn convert(
        &self,
        request: &Value,
        cancel: &CancellationToken,
    ) -> Result<ConvertResult, PcbError> {
        let jobs = self.jobs();
        let stop = CancellationToken::new();
        let watch = {
            let stop = stop.clone();
            let (cancel, jobs) = (cancel.clone(), jobs.clone());
            tokio::spawn(async move {
                tokio::select! {
                    () = cancel.cancelled() => {}
                    () = jobs.cancelled() => {}
                    () = stop.cancelled() => return,
                }
                stop.cancel();
            })
        };
        let result = async {
            let _turn = tokio::select! {
                turn = self.converting.lock() => turn,
                () = stop.cancelled() => return Err(PcbError::Cancelled),
            };
            if stop.is_cancelled() {
                return Err(PcbError::Cancelled);
            }
            let runtime = self.runtime().await.map_err(|error| PcbError::Unavailable(error.to_string()))?;
            let started = Instant::now();
            let converted = generate(request, &runtime.executable, &stop).await;
            match &converted {
                Ok(result) => log::info!(
                    "Generated {} in {} ms.",
                    result
                        .programs
                        .iter()
                        .map(|program| program.name.as_str())
                        .collect::<Vec<_>>()
                        .join(", "),
                    started.elapsed().as_millis()
                ),
                Err(PcbError::Unavailable(_)) => self.forget_runtime(),
                Err(_) => {}
            }
            converted
        }
        .await;
        stop.cancel();
        let _ = watch.await;
        match result {
            Err(_) if cancel.is_cancelled() || jobs.is_cancelled() => Err(PcbError::Cancelled),
            Err(error) => {
                if !matches!(error, PcbError::Cancelled) {
                    log::warn!("PCB generation failed: {error}");
                }
                Err(error)
            }
            ok => ok,
        }
    }
}

/// The conversion itself: every run the request takes, in order.
async fn generate(
    input: &Value,
    executable: &str,
    cancel: &CancellationToken,
) -> Result<ConvertResult, PcbError> {
    let request = validate_request(input)?;
    let hashes: Vec<String> = request.files.iter().map(|file| sha256_hex(&file.content)).collect();
    let inputs: Vec<(String, &str)> = (0..request.files.len())
        .map(|index| (input_filename(&request, index), request.files[index].content.as_str()))
        .collect();
    let work = create_work(&inputs).await?;
    let runs = conversions(&request);
    let mut programs: Vec<ConvertedProgram> = vec![];
    let mut previews = 0usize;
    let mut warnings_of_runs: Vec<String> = vec![];
    let (mut raw_total, mut returned_total, mut log_total) = (0u64, 0usize, 0usize);
    let deadline = Instant::now() + Duration::from_millis(LIMITS.timeout);
    for run in &runs {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(failed("pcb2gcode exceeded its generation time limit."));
        }
        if cancel.is_cancelled() {
            return Err(PcbError::Cancelled);
        }
        let output = work.path.join("output");
        tokio::fs::create_dir(&output).await.map_err(|error| failed(error.to_string()))?;
        // Every drill file sees the same Gerbers, so bounds, zero-start, and back mirroring use
        // exactly the same reference. Excellon tool tables stay separate.
        let args = build_arguments(&request, run);
        let expected: HashMap<String, InputId> = expected_outputs(&request, run).into_iter().collect();
        let logged = run_process(
            executable,
            &args,
            Some(&work.path),
            remaining,
            LIMITS.log.saturating_sub(log_total),
            cancel,
        )
        .await
        .map_err(|error| match error {
            ProcessError::Start(message) => PcbError::Unavailable(message),
            ProcessError::Run(_) if cancel.is_cancelled() => PcbError::Cancelled,
            ProcessError::Run(message) => failed(message),
        })?;
        if Instant::now() > deadline {
            return Err(failed("pcb2gcode exceeded its generation time limit."));
        }
        if cancel.is_cancelled() {
            return Err(PcbError::Cancelled);
        }
        let log = logged;
        let job_name = if run.mask { "Mask layers" } else { "Gerber files" };
        let heading = if runs.len() > 1 {
            format!(
                "[{}]\n",
                run.drill
                    .and_then(|drill| request.files.get(drill))
                    .map_or(job_name, |file| file.name.as_str())
            )
        } else {
            String::new()
        };
        log_total += heading.len() * 2 + log.stdout.len() + log.stderr.len();
        if log_total > LIMITS.log {
            return Err(failed("pcb2gcode diagnostic output exceeded its limit."));
        }
        // `plunged_wider` replaces pcb2gcode's count of holes plunged by the end mill.
        let stderr = without_plunge_count(&log.stderr);
        if !stderr.trim().is_empty() {
            let joined = format!("{heading}{stderr}");
            let collapsed: String = joined.split_whitespace().collect::<Vec<_>>().join(" ");
            warnings_of_runs.push(collapsed.chars().take(4000).collect());
        }
        let listed = list_output(&output).await?;
        if listed.len() > LIMITS.output_count {
            return Err(failed("pcb2gcode produced too many output files."));
        }
        let mut produced_roles: Vec<InputId> = vec![];
        for entry in &listed {
            let (nc, svg) = (entry.name.ends_with(".nc"), entry.name.ends_with(".svg"));
            if !nc && !svg {
                continue;
            }
            if !entry.file {
                return Err(failed("pcb2gcode produced an invalid output file."));
            }
            raw_total += entry.size;
            if entry.size > LIMITS.output_file as u64 || raw_total > LIMITS.output_total as u64 {
                return Err(failed("pcb2gcode output exceeded its size limit."));
            }
            let role = if nc {
                match expected.get(&entry.name) {
                    Some(role) => Some(*role),
                    None => return Err(failed("pcb2gcode produced an unexpected CNC program.")),
                }
            } else {
                None
            };
            if let Some(role) = role {
                produced_roles.push(role);
            }
            let drill_preview = entry.name == "original_drill.svg" || entry.name == "original_milldrill.svg";
            if !run.keep_gerbers && role != Some(InputId::Drill) && !drill_preview {
                continue;
            }
            let bytes =
                tokio::fs::read(output.join(&entry.name)).await.map_err(|error| failed(error.to_string()))?;
            let produced = String::from_utf8(bytes)
                .map_err(|_| failed(format!("pcb2gcode produced {} that is not valid UTF-8.", entry.name)))?;
            if produced.trim().is_empty() {
                return Err(failed(format!("pcb2gcode produced an empty {}.", entry.name)));
            }
            if let Some(role) = role {
                let (source, wider) = produced_program(&produced, role, &request, run.drill, &hashes)?;
                if let Some(wider) = wider {
                    warnings_of_runs
                        .push(format!("{heading}{wider}").split_whitespace().collect::<Vec<_>>().join(" "));
                }
                if source.len() > LIMITS.output_file {
                    return Err(failed("Annotated output exceeded its size limit."));
                }
                returned_total += source.len();
                let name = match (role, run.drill) {
                    (InputId::Drill, Some(drill)) => drill_output_name(&request, drill),
                    _ => entry.name.clone(),
                };
                programs.push(ConvertedProgram { name, source });
            } else if is_svg(&produced) {
                returned_total += produced.len();
                previews += 1;
            }
            if returned_total > LIMITS.output_total {
                return Err(failed("pcb2gcode output exceeded its size limit."));
            }
            if programs.len() + previews > LIMITS.output_count {
                return Err(failed("pcb2gcode produced too many output files."));
            }
        }
        let mut roles: Vec<InputId> = vec![];
        for index in files_for_job(&request, run) {
            let role = request.files[index].role;
            if !roles.contains(&role) {
                roles.push(role);
            }
        }
        for role in roles {
            if !produced_roles.contains(&role) {
                let drill = if role == InputId::Drill {
                    run.drill
                        .and_then(|drill| request.files.get(drill))
                        .map(|file| format!(" for {}", file.name))
                        .unwrap_or_default()
                } else {
                    String::new()
                };
                return Err(failed(format!(
                    "pcb2gcode did not produce the requested {} CNC program{drill}. Check the input layer and diagnostic output. {}",
                    role.as_str(),
                    last_units(&log.stdout, 1000)
                )));
            }
        }
        // Discard repeated copper/outline output before the next Excellon run.
        tokio::fs::remove_dir_all(&output).await.map_err(|error| failed(error.to_string()))?;
    }
    let order = program_order(&request);
    let rank = |name: &str| order.iter().position(|item| item == name).map_or(-1, |index| index as i64);
    programs.sort_by_key(|program| rank(&program.name));
    let mut warnings = conversion_warnings(&request);
    warnings.extend(warnings_of_runs);
    Ok(ConvertResult { programs, warnings })
}

/// pcb2gcode's stderr without its first "N holes were bigger than the milling tool." line.
fn without_plunge_count(stderr: &str) -> String {
    let mut removed = false;
    let mut kept = String::new();
    for line in stderr.split_inclusive('\n') {
        let text = line.strip_suffix('\n').unwrap_or(line);
        let plunged = text
            .strip_prefix("Warning: ")
            .and_then(|rest| {
                let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
                (digits > 0).then(|| &rest[digits..])
            })
            .is_some_and(|rest| {
                [
                    " hole was bigger than the milling tool.",
                    " holes was bigger than the milling tool.",
                    " hole were bigger than the milling tool.",
                    " holes were bigger than the milling tool.",
                ]
                .contains(&rest)
            });
        if plunged && !removed {
            removed = true;
            continue;
        }
        kept.push_str(line);
    }
    kept
}
