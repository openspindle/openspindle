//! PCB conversion with pcb2gcode: the request checked, pcb2gcode's arguments,
//! its jobs and what OpenSpindle makes of its output. Where the files go and how pcb2gcode runs
//! is the host's (`openspindle_host::pcb::convert`), which runs the jobs these describe.

use openspindle_reasons::{ParamIssue, ParamIssueKind, ParamKey};
use std::collections::BTreeSet;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Map, Value};

use super::generation::generated_tool_slots;
use super::manifest::{INPUTS, InputId, LIMITS, PARAMETERS, ParameterKind, is_drill_file};
use super::mask_paths::{MaskParameters, mask_program};
use openspindle_nc::numbers::{fixed, number_text, parse_number, round_half_up, trim_space};

/// The request is not one the converter takes.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum InputError {
    /// Its files or its form are not, as `message` says; `slots` are the tool slots a program used
    /// where it used more than one, which a PCB operation does not support.
    #[error("{message}")]
    Invalid { message: String, slots: Option<Vec<String>> },
    /// A parameter's value is not one it takes.
    #[error("{0:?}")]
    Parameter(ParamIssue),
}

fn fail<T>(message: impl Into<String>) -> Result<T, InputError> {
    Err(InputError::Invalid { message: message.into(), slots: None })
}

/// A Gerber or drill file of the request, by the role it plays.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PcbInputFile {
    pub role: InputId,
    pub name: String,
    pub content: String,
}

/// A checked request: its files, and every parameter's value, each the supplied one or its
/// default, in the manifest's order.
#[derive(Debug, Clone, PartialEq)]
pub struct ConvertRequest {
    pub files: Vec<PcbInputFile>,
    pub parameters: Map<String, Value>,
}

impl ConvertRequest {
    fn number(&self, id: &str) -> f64 {
        self.parameters.get(id).and_then(Value::as_f64).unwrap_or(0.0)
    }

    fn flag(&self, id: &str) -> bool {
        self.parameters.get(id).and_then(Value::as_bool).unwrap_or(false)
    }

    fn text(&self, id: &str) -> &str {
        self.parameters.get(id).and_then(Value::as_str).unwrap_or("")
    }

    /// The drill files' indexes in `files`, in order.
    pub fn drills(&self) -> Vec<usize> {
        (0..self.files.len()).filter(|index| self.files[*index].role == InputId::Drill).collect()
    }

    /// What clearing a mask takes of its values.
    pub fn mask_parameters(&self) -> MaskParameters {
        MaskParameters {
            mask_diameter: self.number("maskDiameter"),
            mask_stepover: self.number("maskStepover"),
            mask_edge_passes: self.number("maskEdgePasses"),
            mask_passes: self.number("maskPasses"),
            mask_depth: self.number("maskDepth"),
            mask_lead_radius: self.number("maskLeadRadius"),
            mask_feed: self.number("maskFeed"),
            mask_vertfeed: self.number("maskVertfeed"),
            zsafe: self.number("zsafe"),
        }
    }

    pub fn mills_holes(&self) -> bool {
        !self.drills().is_empty() && self.text("drillMethod") == "mill"
    }

    pub fn milldrill_diameter(&self) -> f64 {
        self.number("milldrillDiameter")
    }

    pub fn mirror_axis(&self) -> f64 {
        self.number("mirrorAxis")
    }

    fn has(&self, role: InputId) -> bool {
        self.files.iter().any(|file| file.role == role)
    }
}

fn is_mask(role: InputId) -> bool {
    matches!(role, InputId::FrontMask | InputId::BackMask)
}

fn role_of(text: &str) -> Option<InputId> {
    INPUTS.iter().find(|input| input.id.as_str() == text).map(|input| input.id)
}

fn label_of(role: InputId) -> &'static str {
    INPUTS.iter().find(|input| input.id == role).map_or("", |input| input.label)
}

/// The keys of an object, when `value` is one.
fn keys(value: &Value) -> Option<Vec<&str>> {
    value.as_object().map(|object| object.keys().map(String::as_str).collect())
}

fn has_control(text: &str, allowed: &[char]) -> bool {
    text.chars().any(|character| {
        let code = character as u32;
        (code < 0x20 || code == 0x7f) && !allowed.contains(&character)
    })
}

/// Checks a generator request as the does, with its messages.
pub fn validate_request(input: &Value) -> Result<ConvertRequest, InputError> {
    let version_one = input.get("schemaVersion").and_then(Value::as_f64) == Some(1.0);
    let known = keys(input)
        .is_some_and(|keys| keys.iter().all(|key| ["schemaVersion", "files", "parameters"].contains(key)));
    if !version_one || !known {
        return fail("Expected a version 1 generator request.");
    }
    let Some(entries) =
        input.get("files").and_then(Value::as_array).filter(|files| !files.is_empty() && files.len() <= 16)
    else {
        return fail("Choose up to 16 Gerber/drill files.");
    };
    let mut seen: BTreeSet<&'static str> = BTreeSet::new();
    let mut total = 0;
    let mut files = vec![];
    for entry in entries {
        let known =
            keys(entry).is_some_and(|keys| keys.iter().all(|key| ["role", "name", "content"].contains(key)));
        let Some(role) = entry.get("role").and_then(Value::as_str).and_then(role_of).filter(|_| known) else {
            return fail("Unknown input file role.");
        };
        if seen.contains(role.as_str()) && role != InputId::Drill {
            return fail(format!("Only one {} file is supported.", role.as_str()));
        }
        seen.insert(role.as_str());
        let name = entry.get("name").and_then(Value::as_str);
        let Some(name) = name.filter(|name| {
            !trim_space(name).is_empty()
                && name.encode_utf16().count() <= 180
                && !has_control(name, &[])
                && !name.contains(['/', '\\'])
                && *name != "."
                && *name != ".."
        }) else {
            return fail("File names must be plain names without paths or control characters.");
        };
        let content = entry.get("content").and_then(Value::as_str);
        let Some(content) = content
            .filter(|content| !trim_space(content).is_empty() && !has_control(content, &['\t', '\n', '\r']))
        else {
            return fail(format!("{name} must contain valid UTF-8 text."));
        };
        if is_drill_file(name, content) != (role == InputId::Drill) {
            return fail(if role == InputId::Drill {
                format!(
                    "{name} is a Gerber file: Drill and Mill Drill operations take an Excellon drill file."
                )
            } else {
                format!("{name} is a drill file: {} operations take a Gerber file.", label_of(role))
            });
        }
        let size = content.len();
        total += size;
        if size > LIMITS.input_file || total > LIMITS.input_total {
            return fail("Input exceeds the 8 MiB per-file or 16 MiB total limit.");
        }
        files.push(PcbInputFile { role, name: name.to_owned(), content: content.to_owned() });
    }
    let empty = Value::Object(Map::new());
    let supplied = match input.get("parameters") {
        None | Some(Value::Null) => &empty,
        Some(value) => value,
    };
    let Some(supplied) = supplied.as_object() else { return fail("Parameters must be an object.") };
    if supplied.keys().any(|id| !PARAMETERS.iter().any(|parameter| parameter.id == id)) {
        return fail("Unknown machining parameter.");
    }
    let mut values = Map::new();
    for parameter in PARAMETERS.iter() {
        let value = match supplied.get(parameter.id) {
            Some(value) => value.clone(),
            None => match parameter.kind {
                ParameterKind::Number { default, .. } => Value::from(default),
                ParameterKind::Boolean { default } => Value::Bool(default),
                ParameterKind::Select { default, .. } => Value::String(default.to_owned()),
            },
        };
        let refuse = |kind| {
            Err(InputError::Parameter(ParamIssue { key: ParamKey::Pcb(parameter.id.to_owned()), kind }))
        };
        match parameter.kind {
            ParameterKind::Number { min, max, step, unit, .. } => {
                let Some(number) =
                    value.as_f64().filter(|number| number.is_finite() && *number >= min && *number <= max)
                else {
                    let unit = unit.map(str::to_owned);
                    return refuse(ParamIssueKind::OutOfRange { min: Some(min), max: Some(max), unit });
                };
                let steps = (number - min) / step;
                if (steps - round_half_up(steps)).abs() > 1e-6 {
                    return refuse(ParamIssueKind::Step { step });
                }
            }
            ParameterKind::Boolean { .. } => {
                if !value.is_boolean() {
                    return refuse(ParamIssueKind::NotAValue);
                }
            }
            ParameterKind::Select { options, .. } => {
                if !options.iter().any(|option| value.as_str() == Some(option.value)) {
                    return refuse(ParamIssueKind::NotAChoice);
                }
            }
        }
        values.insert(parameter.id.to_owned(), value);
    }
    let request = ConvertRequest { files, parameters: values };
    if request.flag("zeroStart") && request.drills().len() > 1 && seen.len() == 1 {
        return fail(
            "Separate drill files need a shared board reference when shifting to zero. Add the Edge.Cuts or copper Gerber, or disable Shift project to zero to preserve the shared KiCad origin.",
        );
    }
    if request.number("zchange") < request.number("zsafe") {
        return fail("Tool change height must be at least travel clearance.");
    }
    let masks = request.files.iter().any(|file| is_mask(file.role));
    let others = request.files.iter().any(|file| !is_mask(file.role));
    if request.flag("zeroStart") && masks && others {
        return fail(
            "Mask and other PCB layers convert separately. Disable Shift project to zero to preserve their shared origin.",
        );
    }
    if seen.contains("outline")
        && request.number("bridges") > 0.0
        && (request.number("bridgesnum") < 1.0 || request.number("zbridges") <= request.number("zcut"))
    {
        return fail("Holding tabs require a positive count and a tab top above the final outline depth.");
    }
    Ok(request)
}

/// A parameter as pcb2gcode's flags take it: numbers as `number_text` writes them.
fn value_text(value: Option<&Value>) -> String {
    match value {
        Some(Value::Number(number)) => number_text(number.as_f64().unwrap_or(0.0)),
        Some(Value::Bool(flag)) => flag.to_string(),
        Some(Value::String(text)) => text.clone(),
        _ => String::new(),
    }
}

/// One pcb2gcode run: its drill file (an index into the request's files), whether it converts
/// the mask layers, and whether its Gerber programs are kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Conversion {
    pub drill: Option<usize>,
    pub mask: bool,
    pub keep_gerbers: bool,
}

/// The runs a request takes: one per drill file, or one without; the first keeps the Gerbers'
/// programs. With an outline, milled holes take its cutter, so the Gerbers convert in a run of
/// their own. Mask layers always convert in a run of their own: pcb2gcode's polarity inversion
/// applies to every Gerber of a run.
pub fn conversions(request: &ConvertRequest) -> Vec<Conversion> {
    let drills = request.drills();
    let drill_jobs: Vec<Option<usize>> = if !drills.is_empty() {
        drills.iter().map(|drill| Some(*drill)).collect()
    } else if request.files.iter().any(|file| !is_mask(file.role)) {
        vec![None]
    } else {
        vec![]
    };
    let jobs: Vec<Option<usize>> = if request.mills_holes() && request.has(InputId::Outline) {
        std::iter::once(None).chain(drill_jobs).collect()
    } else {
        drill_jobs
    };
    let mut conversions: Vec<Conversion> = jobs
        .into_iter()
        .enumerate()
        .map(|(index, drill)| Conversion { drill, mask: false, keep_gerbers: index == 0 })
        .collect();
    if request.files.iter().any(|file| is_mask(file.role)) {
        conversions.push(Conversion { drill: None, mask: true, keep_gerbers: true });
    }
    conversions
}

/// The request's files a run converts: the mask layers alone or none of them, and of the drill
/// files only its own.
pub fn files_for_job(request: &ConvertRequest, conversion: &Conversion) -> Vec<usize> {
    (0..request.files.len())
        .filter(|index| {
            let file = &request.files[*index];
            is_mask(file.role) == conversion.mask
                && (file.role != InputId::Drill || Some(*index) == conversion.drill)
        })
        .collect()
}

/// Where a file goes in a run's folder.
pub fn input_filename(request: &ConvertRequest, index: usize) -> String {
    let file = &request.files[index];
    if file.role != InputId::Drill {
        return format!("input-{}.gbr", file.role.as_str());
    }
    let drills = request.drills();
    let position = drills.iter().position(|drill| *drill == index).unwrap_or(0);
    if drills.len() > 1 { format!("input-drill-{}.drl", position + 1) } else { "input-drill.drl".to_owned() }
}

/// Only fixed flags and validated values: no shell, arbitrary flags, config or preamble files.
pub fn build_arguments(request: &ConvertRequest, conversion: &Conversion) -> Vec<String> {
    let parameter = |id: &str| value_text(request.parameters.get(id));
    let files = files_for_job(request, conversion);
    let roles: BTreeSet<&'static str> =
        files.iter().map(|index| request.files[*index].role.as_str()).collect();
    let millholes = roles.contains("drill") && request.text("drillMethod") == "mill";
    let mut args: Vec<String> = [
        "--noconfigfile",
        "--metric",
        "--metricoutput",
        "--vectorial",
        "--nog64",
        "--nog91-1",
        "--output-dir=output",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    args.push(format!("--zsafe={}", parameter("zsafe")));
    args.push(format!("--zchange={}", parameter("zchange")));
    args.push(format!("--zero-start={}", if request.flag("zeroStart") { 1 } else { 0 }));
    if roles.contains("drill") {
        args.push("--nog81".to_owned());
    }
    if roles.contains("back")
        || roles.contains("back-mask")
        || (roles.contains("drill") && request.text("drillSide") == "back")
        || (roles.contains("outline") && request.text("cutSide") == "back")
    {
        args.push(format!("--mirror-axis={}", parameter("mirrorAxis")));
    }
    for index in &files {
        let role = request.files[*index].role;
        let input = if is_mask(role) { role.as_str().trim_end_matches("-mask") } else { role.as_str() };
        args.push(format!("--{input}={}", input_filename(request, *index)));
        args.push(format!("--{input}-output={}.nc", role.as_str()));
    }
    if millholes {
        args.push("--milldrill-output=milldrill.nc".to_owned());
    }
    let mut fields: Vec<(&str, &str)> = vec![];
    if roles.contains("front") || roles.contains("back") {
        fields.extend([
            ("zwork", "zwork"),
            ("millDiameter", "mill-diameters"),
            ("isolationWidth", "isolation-width"),
            ("millFeed", "mill-feed"),
            ("millVertfeed", "mill-vertfeed"),
            ("millSpeed", "mill-speed"),
        ]);
    }
    // One pass round each opening: `mask_program` lays out the passes inside it.
    if conversion.mask {
        args.push("--invert-gerbers".to_owned());
        args.push("--isolation-width=0".to_owned());
        assign(
            &mut fields,
            &[
                ("maskDepth", "zwork"),
                ("maskDiameter", "mill-diameters"),
                ("maskFeed", "mill-feed"),
                ("maskVertfeed", "mill-vertfeed"),
                ("maskSpeed", "mill-speed"),
            ],
        );
    }
    // Milling holes takes pcb2gcode's outline cutter: an outline in the same run is then only
    // the board reference, and the outline's program comes from a run of its own.
    if roles.contains("outline") && !millholes {
        assign(
            &mut fields,
            &[
                ("zcut", "zcut"),
                ("cutterDiameter", "cutter-diameter"),
                ("cutInfeed", "cut-infeed"),
                ("cutFeed", "cut-feed"),
                ("cutVertfeed", "cut-vertfeed"),
                ("cutSpeed", "cut-speed"),
                ("cutSide", "cut-side"),
                ("bridges", "bridges"),
                ("bridgesnum", "bridgesnum"),
                ("zbridges", "zbridges"),
            ],
        );
    }
    if roles.contains("drill") {
        assign(
            &mut fields,
            &[
                ("zdrill", "zdrill"),
                ("drillFeed", "drill-feed"),
                ("drillSpeed", "drill-speed"),
                ("drillSide", "drill-side"),
            ],
        );
    }
    for (id, flag) in fields {
        args.push(format!("--{flag}={}", parameter(id)));
    }
    // pcb2gcode mills every hole from the minimum diameter up, here 0, so none is left to
    // drill; it still requires the drill feed and speed above.
    if millholes {
        args.extend([
            "--min-milldrill-hole-diameter=0".to_owned(),
            format!("--milldrill-diameter={}", parameter("milldrillDiameter")),
            format!("--zmilldrill={}", parameter("zdrill")),
            format!("--cutter-diameter={}", parameter("milldrillDiameter")),
            format!("--zcut={}", parameter("zdrill")),
            format!("--cut-infeed={}", parameter("milldrillInfeed")),
            format!("--cut-feed={}", parameter("milldrillFeed")),
            format!("--cut-vertfeed={}", parameter("drillFeed")),
            format!("--cut-speed={}", parameter("drillSpeed")),
        ]);
    }
    args
}

/// `Object.assign` of fields: a key already there keeps its place and takes the new flag.
fn assign<'a>(fields: &mut Vec<(&'a str, &'a str)>, more: &[(&'a str, &'a str)]) {
    for &(id, flag) in more {
        match fields.iter_mut().find(|(existing, _)| *existing == id) {
            Some(field) => field.1 = flag,
            None => fields.push((id, flag)),
        }
    }
}

/// The programs a run is expected to produce, by output file name, and the role of each.
pub fn expected_outputs(request: &ConvertRequest, conversion: &Conversion) -> Vec<(String, InputId)> {
    let millholes = request.mills_holes();
    files_for_job(request, conversion)
        .into_iter()
        .map(|index| {
            let role = request.files[index].role;
            let name = if role == InputId::Drill && millholes {
                "milldrill.nc".to_owned()
            } else {
                format!("{}.nc", role.as_str())
            };
            (name, role)
        })
        .collect()
}

/// The program name a drill file's output takes: drill.nc, or one per file named after it.
pub fn drill_output_name(request: &ConvertRequest, index: usize) -> String {
    let drills = request.drills();
    if drills.len() == 1 {
        return "drill.nc".to_owned();
    }
    let position = drills.iter().position(|drill| *drill == index).unwrap_or(0);
    let name = &request.files[index].name;
    let without_extension = match name.rfind('.') {
        Some(dot) if dot + 1 < name.len() => &name[..dot],
        _ => name.as_str(),
    };
    let mut replaced = String::new();
    let mut in_run = false;
    for character in without_extension.chars() {
        if character.is_ascii_alphanumeric() || matches!(character, '.' | '_' | '-') {
            replaced.push(character);
            in_run = false;
        } else if !in_run {
            replaced.push('-');
            in_run = true;
        }
    }
    let trimmed = replaced.trim_matches(|character| matches!(character, '.' | '-'));
    let stem: String = trimmed.chars().take(80).collect();
    let stem = if stem.is_empty() { "holes".to_owned() } else { stem };
    format!("drill-{}-{stem}.nc", position + 1)
}

/// A value in a program comment: line breaks and control characters as spaces, at most 180
/// UTF-16 units.
fn comment(value: &str) -> String {
    let mut text = String::new();
    let mut units = 0;
    for character in value.chars() {
        let character = if (character as u32) < 0x20 || character as u32 == 0x7f { ' ' } else { character };
        units += character.len_utf16();
        if units > 180 {
            break;
        }
        text.push(character);
    }
    text
}

/// Refuses a program that uses more than one tool slot: PCB operations support one tool.
pub fn require_single_tool(source: &str, role: InputId) -> Result<(), InputError> {
    let slots = generated_tool_slots(source);
    if slots.len() <= 1 {
        return Ok(());
    }
    let tools: Vec<String> = slots.iter().map(|slot| format!("T{slot}")).collect();
    let hint =
        if role == InputId::Drill { " Choose Mill Drill to make every hole with one end mill." } else { "" };
    Err(InputError::Invalid {
        message: format!(
            "This {} file generates multiple tool slots ({}). PCB operations support one tool.{hint}",
            role.as_str(),
            tools.join(", ")
        ),
        slots: Some(tools),
    })
}

fn millimetres(value: f64) -> String {
    format!("{} mm", number_text(parse_number(&fixed(value, 3))))
}

static HOLE_SIZES: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"(?m)^\( Hole sizes:(.*)\)$").ok());
static HOLE_SIZE: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"\[([^\]]+)mm\]").ok());

/// pcb2gcode plunges every hole no wider than the end mill, and warns that those "were bigger
/// than the milling tool". Names the sizes in the milldrill program's header that come out
/// wider than drawn instead, or returns None.
pub fn plunged_wider(program: &str, diameter: f64) -> Option<String> {
    let header = HOLE_SIZES
        .as_ref()
        .and_then(|pattern| pattern.captures(program))
        .and_then(|captures| captures.get(1))
        .map_or("", |header| header.as_str());
    let narrower: Vec<f64> = HOLE_SIZE
        .as_ref()
        .map(|pattern| {
            pattern
                .captures_iter(header)
                .filter_map(|captures| captures.get(1).map(|size| parse_number(size.as_str())))
                .filter(|size| *size < diameter && millimetres(*size) != millimetres(diameter))
                .collect()
        })
        .unwrap_or_default();
    if narrower.is_empty() {
        return None;
    }
    let sizes: Vec<String> = narrower.iter().map(|size| millimetres(*size)).collect();
    let listed = match sizes.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        _ => sizes[0].clone(),
    };
    Some(format!(
        "The {listed} holes are smaller than the {} end mill and come out {} wide.",
        millimetres(diameter),
        millimetres(diameter)
    ))
}

/// A produced program with OpenSpindle's header: its toolpath, its inputs and their SHA-256
/// (`hashes`, hex, in the request's order), and whether OpenSpindle laid out its cuts.
pub fn augment_program(
    source: &str,
    label: &str,
    request: &ConvertRequest,
    laid_out: bool,
    hashes: &[String],
) -> String {
    let mut lines = vec!["; OpenSpindle PCB".to_owned(), format!("; Toolpath: {}", comment(label))];
    for (file, hash) in request.files.iter().zip(hashes) {
        lines.push(format!("; Input: {} | SHA256 {hash}", comment(&file.name)));
    }
    lines.push(if laid_out {
        "; pcb2gcode's setup and end follow unchanged; OpenSpindle laid out the passes in each opening. Review setup and tooling before Run.".to_owned()
    } else {
        "; Original machining commands follow unchanged. Review setup and tooling before Run.".to_owned()
    });
    lines.push(String::new());
    lines.push(source.to_owned());
    lines.join("\n")
}

/// A role's program as OpenSpindle returns it, from pcb2gcode's output for that role: a mask's
/// cuts laid out (`mask_program`), checked for one tool, and headed (`augment_program`); and a
/// warning for milled holes plunged wider than drawn.
pub fn produced_program(
    produced: &str,
    role: InputId,
    request: &ConvertRequest,
    drill: Option<usize>,
    hashes: &[String],
) -> Result<(String, Option<String>), InputError> {
    let laid_out = is_mask(role);
    let content =
        if laid_out { mask_program(produced, &request.mask_parameters()) } else { produced.to_owned() };
    require_single_tool(&content, role)?;
    let wider = if role == InputId::Drill && request.mills_holes() {
        plunged_wider(&content, request.milldrill_diameter())
    } else {
        None
    };
    let mut label = label_of(role).to_owned();
    if role == InputId::Drill
        && request.drills().len() > 1
        && let Some(drill) = drill.and_then(|drill| request.files.get(drill))
    {
        label = format!("{label}: {}", drill.name);
    }
    Ok((augment_program(&content, &label, request, laid_out, hashes), wider))
}

/// The order programs come back in: front and back, then masks, then holes, outline last;
/// separate sides remain separate programs and physical setups.
pub fn program_order(request: &ConvertRequest) -> Vec<String> {
    let mut order: Vec<String> =
        ["front.nc", "back.nc", "front-mask.nc", "back-mask.nc"].into_iter().map(str::to_owned).collect();
    order.extend(request.drills().into_iter().map(|drill| drill_output_name(request, drill)));
    order.push("outline.nc".to_owned());
    order
}

/// The warnings every conversion gives, before what its runs report.
pub fn conversion_warnings(request: &ConvertRequest) -> Vec<String> {
    let mut warnings = vec![
        "Machining values are examples, not a verified tool/material recipe. Confirm the work offset, tooling, clearances and depth before Run.".to_owned(),
        "SVGs show pcb2gcode geometry before back-side mirroring. OpenSpindle previews the actual generated CNC coordinates.".to_owned(),
    ];
    let back = request.has(InputId::Back)
        || request.has(InputId::BackMask)
        || (!request.drills().is_empty() && request.text("drillSide") == "back")
        || (request.has(InputId::Outline) && request.text("cutSide") == "back");
    if back {
        warnings.push(format!(
            "Back-side operations mirror about X={} mm. Flip and align the board before the separate back-side setup.",
            number_text(request.mirror_axis())
        ));
    }
    warnings
}
