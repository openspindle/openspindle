//! The OpenSpindle STEP-NC container: an ISO 10303-21 file whose AP238 documentary
//! workplans attach each operation's exact NC text, next to an opaque JSON payload that holds
//! the application data. It knows nothing about the payload; see docs/step-nc-projects.md.

use std::collections::{HashMap, HashSet};

use openspindle_domain::operations::operation::OPERATION_LIMITS;
use openspindle_domain::tools::tool::TOOL_COUNT_LIMIT;
use openspindle_nc::block::is_space;
use openspindle_nc::numbers::grouped;
use openspindle_nc::numbers::{number_text, parse_number};
use serde::Serialize;
use serde_json::Value;

use crate::base64_json::{Base64Json, decode_base64_json, encode_base64_json};
use crate::platform::files::FILE_KINDS;

const SCHEMA: &str = "MODEL_BASED_INTEGRATED_MANUFACTURING_SCHEMA";
/// The container profile. Payloads carry their own schema version.
const PROFILE: &str = "OpenSpindle STEP-NC project archive v1";
const MIB: usize = 1024 * 1024;
/// Base64 characters per payload chunk item.
const CHUNK_CHARACTERS: usize = 65536;
/// DATA records of the documentary graph: the fixed project structure, one per payload chunk,
/// two per setup workplan and at most ten per instruction (a pending operation's).
const FIXED_RECORDS: usize = 16;
const WORKPLAN_RECORDS: usize = 2;
const INSTRUCTION_RECORDS: usize = 10;

/// What a project file may hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProjectLimits {
    /// The complete STEP-NC text, in UTF-8 bytes.
    pub file_bytes: usize,
    /// The decoded JSON payload, in UTF-8 bytes.
    pub snapshot_bytes: usize,
    pub setups: usize,
    pub operations_per_setup: usize,
    pub tools: usize,
    /// Models its fixtures use, each with its display mesh.
    pub models: usize,
    pub height_maps: usize,
    /// DATA entity records: the largest graph a project within the limits above produces.
    /// Encoding and decoding enforce this one limit, so every file that saves also opens.
    pub entities: usize,
}

const FILE_BYTES: usize = FILE_KINDS.project.max_bytes;
const MAX_CHUNKS: usize = FILE_BYTES.div_ceil(CHUNK_CHARACTERS);
/// The payload item list (manifest plus chunks) is the largest aggregate of the profile.
const MAX_AGGREGATE: usize = MAX_CHUNKS + 1;
/// The profile nests aggregates two deep; this bounds the parser, not the profile.
const MAX_NESTING: usize = 12;

pub const PROJECT_LIMITS: ProjectLimits = ProjectLimits {
    file_bytes: FILE_BYTES,
    snapshot_bytes: 100 * MIB,
    setups: 100,
    operations_per_setup: OPERATION_LIMITS.operations_per_setup,
    tools: TOOL_COUNT_LIMIT,
    models: 64,
    height_maps: 100,
    entities: FIXED_RECORDS
        + MAX_CHUNKS
        + 100 * (WORKPLAN_RECORDS + OPERATION_LIMITS.operations_per_setup * INSTRUCTION_RECORDS),
};

fn file_limit_message() -> String {
    format!("The project exceeds the {} MB file limit.", PROJECT_LIMITS.file_bytes / MIB)
}

fn entity_limit_message() -> String {
    format!(
        "The project exceeds the limit of {} STEP entity records.",
        grouped(PROJECT_LIMITS.entities as u64)
    )
}

fn exceeds_file_limit(text: &str) -> bool {
    text.len() > PROJECT_LIMITS.file_bytes
}

fn exceeds_entity_limit(records: usize) -> bool {
    records > PROJECT_LIMITS.entities
}

/// One instruction leaf of a workplan: an operation's exact NC, or an operation without NC yet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum StepNcInstruction {
    Source {
        /// Prefix of the attached document's identifier.
        id: String,
        name: String,
        nc: String,
    },
    Pending {
        id: String,
        name: String,
    },
}

/// One setup. A workplan without instructions gets a documentary placeholder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StepNcWorkplan {
    pub id: String,
    pub name: String,
    pub instructions: Vec<StepNcInstruction>,
}

/// The documentary part of a project file, derived from its payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StepNcArchive {
    pub name: String,
    pub workplans: Vec<StepNcWorkplan>,
}

/// A decoded payload's value plus the archive it implies, which the file must match exactly.
#[derive(Debug, Clone, PartialEq)]
pub struct RestoredPayload<T> {
    pub value: T,
    pub archive: StepNcArchive,
}

/// A Part 21 parameter.
#[derive(Debug, Clone, PartialEq)]
enum StepValue {
    Text(String),
    Number(f64),
    Null,
    Ref(u64),
    List(Vec<StepValue>),
}

/// A DATA record.
#[derive(Debug, Clone, PartialEq)]
struct Entity {
    id: u64,
    name: String,
    values: Vec<StepValue>,
}

/// An instruction's attached NC document: its id is the instruction's plus this.
const SOURCE_SUFFIX: &str = "/source";

fn text(value: &str) -> StepValue {
    StepValue::Text(value.to_owned())
}

/// A leaf that keeps an otherwise empty workplan's executable sequence non-empty.
struct Placeholder {
    executable: &'static str,
    document_id: String,
    document_name: String,
    description: &'static str,
    instruction: &'static str,
}

enum Leaf<'a> {
    Instruction(&'a StepNcInstruction),
    Empty(Placeholder),
}

fn empty_project(name: &str) -> Placeholder {
    Placeholder {
        executable: "Empty project",
        document_id: "openspindle-project/archive".to_owned(),
        document_name: name.to_owned(),
        description: "Empty OpenSpindle project archive; no NC program.",
        instruction: "Empty OpenSpindle project; no program.",
    }
}

/// A workplan's number as the file names it: "Setup N", whatever the app calls a setup, as
/// opening a file checks the names it was saved with.
fn workplan_number(index: usize) -> String {
    format!("Setup {}", index + 1)
}

fn empty_setup(workplan: &StepNcWorkplan, number: &str) -> Placeholder {
    Placeholder {
        executable: "Empty setup",
        document_id: format!("{}/archive", workplan.id),
        document_name: if workplan.name.is_empty() { number.to_owned() } else { workplan.name.clone() },
        description: "Empty OpenSpindle setup; no NC program.",
        instruction: "Empty OpenSpindle setup; no program.",
    }
}

/// ISO 10303-21 control octets and Unicode code points. Rust text holds no unpaired surrogate,
/// which the refuses.
fn quote(value: &str) -> String {
    let mut result = String::with_capacity(value.len() + 2);
    result.push('\'');
    let mut start = 0;
    for (offset, character) in value.char_indices() {
        let point = character as u32;
        let escape = if character == '\'' {
            "''".to_owned()
        } else if character == '\\' {
            "\\\\".to_owned()
        } else if point < 32 || point == 127 {
            format!("\\X\\{point:02X}")
        } else if point > 126 {
            if point > 0xffff {
                format!("\\X4\\{point:08X}\\X0\\")
            } else {
                format!("\\X2\\{point:04X}\\X0\\")
            }
        } else {
            continue;
        };
        result.push_str(&value[start..offset]);
        result.push_str(&escape);
        start = offset + character.len_utf8();
    }
    result.push_str(&value[start..]);
    result.push('\'');
    result
}

fn print(value: &StepValue, out: &mut String) {
    match value {
        StepValue::Null => out.push('$'),
        StepValue::Text(value) => out.push_str(&quote(value)),
        StepValue::Number(value) => {
            out.push_str(&number_text(*value));
            out.push('.');
        }
        StepValue::List(values) => {
            out.push('(');
            for (index, value) in values.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                print(value, out);
            }
            out.push(')');
        }
        StepValue::Ref(id) => {
            out.push('#');
            out.push_str(&id.to_string());
        }
    }
}

/// The documentary graph as it is built: AP238 documentary workplans preserve source without
/// claiming to reconstruct machining features.
struct Graph {
    entities: Vec<Entity>,
    context: StepValue,
}

impl Graph {
    fn add(&mut self, name: &str, values: Vec<StepValue>) -> StepValue {
        let id = self.entities.len() as u64 + 1;
        self.entities.push(Entity { id, name: name.to_owned(), values });
        StepValue::Ref(id)
    }

    fn property(&mut self, owner: &StepValue, name: &str, items: Vec<StepValue>) {
        let attribute = self.add("ACTION_PROPERTY", vec![text(name), text(""), owner.clone()]);
        let representation =
            self.add("REPRESENTATION", vec![text(name), StepValue::List(items), self.context.clone()]);
        self.add("ACTION_PROPERTY_REPRESENTATION", vec![text(""), text(""), attribute, representation]);
    }

    /// The operator instruction and associated document of a leaf, with its properties.
    fn review(&mut self, executable: &StepValue, leaf: &Leaf, source_type: &StepValue) -> StepValue {
        match leaf {
            Leaf::Instruction(StepNcInstruction::Pending { id, name }) => {
                let kind = self.add("DOCUMENT_TYPE", vec![text("OpenSpindle pending operation recipe")]);
                let recipe = self.add(
                    "DOCUMENT",
                    vec![
                        StepValue::Text(format!("{id}/recipe")),
                        text(name),
                        text("Pending operation; configure and generate its preserved recipe in OpenSpindle before execution. No NC source is available."),
                        kind,
                    ],
                );
                let state = self.add("DESCRIPTIVE_REPRESENTATION_ITEM", vec![text("state"), text("pending")]);
                self.property(executable, "openspindle:operation-state", vec![state]);
                self.add(
                    "MACHINING_OPERATOR_INSTRUCTION",
                    vec![
                        text("Configure operation"),
                        text("Configure and generate this operation in OpenSpindle before running or exporting NC."),
                        text(""),
                        text(""),
                        StepValue::List(vec![recipe]),
                    ],
                )
            }
            Leaf::Instruction(StepNcInstruction::Source { id, name, nc }) => {
                let source = self.add(
                    "DOCUMENT",
                    vec![
                        StepValue::Text(format!("{id}{SOURCE_SUFFIX}")),
                        text(name),
                        text("Machine-specific NC source attached to the OpenSpindle instruction; no AP238 motion conversion."),
                        source_type.clone(),
                    ],
                );
                let item = self.add("DESCRIPTIVE_REPRESENTATION_ITEM", vec![text("nc-source"), text(nc)]);
                self.property(executable, "openspindle:source", vec![item]);
                self.add(
                    "MACHINING_OPERATOR_INSTRUCTION",
                    vec![
                        text("Review source"),
                        text("Review the attached NC program in OpenSpindle."),
                        text(""),
                        text(""),
                        StepValue::List(vec![source]),
                    ],
                )
            }
            Leaf::Empty(placeholder) => {
                let kind = self.add("DOCUMENT_TYPE", vec![text("OpenSpindle project archive")]);
                let document = self.add(
                    "DOCUMENT",
                    vec![
                        text(&placeholder.document_id),
                        text(&placeholder.document_name),
                        text(placeholder.description),
                        kind,
                    ],
                );
                self.add(
                    "MACHINING_OPERATOR_INSTRUCTION",
                    vec![
                        text("Review source"),
                        text(placeholder.instruction),
                        text(""),
                        text(""),
                        StepValue::List(vec![document]),
                    ],
                )
            }
        }
    }

    fn instruction(&mut self, parent: &StepValue, index: usize, leaf: &Leaf, source_type: &StepValue) {
        let label = match leaf {
            Leaf::Empty(placeholder) => placeholder.executable,
            Leaf::Instruction(
                StepNcInstruction::Source { name, .. } | StepNcInstruction::Pending { name, .. },
            ) => name.as_str(),
        };
        let executable = self.add(
            "MACHINING_PROCESS_EXECUTABLE",
            vec![text(label), text("setup instructions"), text(""), text("")],
        );
        self.add(
            "MACHINING_PROCESS_SEQUENCE_RELATIONSHIP",
            vec![text(""), text(""), parent.clone(), executable.clone(), StepValue::Number(index as f64)],
        );
        let review = self.review(&executable, leaf, source_type);
        self.add(
            "MACHINING_OPERATOR_INSTRUCTION_RELATIONSHIP",
            vec![text(""), text(""), executable, review, StepValue::Number(1.0)],
        );
    }
}

/// AP238 documentary workplans preserve source without claiming to reconstruct machining
/// features.
fn documentary_graph(archive: &StepNcArchive, manifest: &str, chunks: &[String]) -> Vec<Entity> {
    let mut graph = Graph { entities: Vec::new(), context: StepValue::Null };
    let app =
        graph.add("APPLICATION_CONTEXT", vec![text("Application protocol for the exchange of CNC data")]);
    graph.add(
        "APPLICATION_PROTOCOL_DEFINITION",
        vec![
            text("international standard"),
            text(&SCHEMA.to_lowercase()),
            StepValue::Number(2020.0),
            app.clone(),
        ],
    );
    let product_context =
        graph.add("PRODUCT_CONTEXT", vec![text("CNC Machining"), app.clone(), text("manufacturing")]);
    let definition_context =
        graph.add("PRODUCT_DEFINITION_CONTEXT", vec![text("CNC Machining"), app, text("manufacturing")]);
    let project = graph.add(
        "MACHINING_PROJECT",
        vec![
            text("openspindle-project"),
            text(&archive.name),
            StepValue::Null,
            StepValue::List(vec![product_context]),
        ],
    );
    let formation = graph.add("PRODUCT_DEFINITION_FORMATION", vec![text("1"), text(""), project]);
    let definition = graph.add("PRODUCT_DEFINITION", vec![text(""), text(""), formation, definition_context]);
    let main = graph.add("MACHINING_WORKPLAN", vec![text(&archive.name), text(""), text(""), text("")]);
    let process =
        graph.add("PRODUCT_DEFINITION_PROCESS", vec![text("machining"), text(""), main.clone(), text("")]);
    graph.add("PROCESS_PRODUCT_ASSOCIATION", vec![text(""), text(""), definition, process]);
    graph.context = graph.add("REPRESENTATION_CONTEXT", vec![text(""), text("units not necessary")]);
    let mut payload_items =
        vec![graph.add(
            "DESCRIPTIVE_REPRESENTATION_ITEM",
            vec![text("openspindle:project:manifest"), text(manifest)],
        )];
    for (index, chunk) in chunks.iter().enumerate() {
        payload_items.push(graph.add(
            "DESCRIPTIVE_REPRESENTATION_ITEM",
            vec![StepValue::Text(format!("openspindle:project:chunk:{index:06}")), text(chunk)],
        ));
    }
    graph.property(&main, "openspindle:project", payload_items);
    let source_type = graph.add("DOCUMENT_TYPE", vec![text("OpenSpindle machine-specific NC source")]);
    for (index, workplan) in archive.workplans.iter().enumerate() {
        // A setup without a name is known by its number alone.
        let number = workplan_number(index);
        let label =
            if workplan.name.is_empty() { number.clone() } else { format!("{number}: {}", workplan.name) };
        let plan =
            graph.add("MACHINING_WORKPLAN", vec![StepValue::Text(label), text(""), text(""), text("")]);
        graph.add(
            "MACHINING_PROCESS_SEQUENCE_RELATIONSHIP",
            vec![text(""), text(""), main.clone(), plan.clone(), StepValue::Number((index + 1) as f64)],
        );
        if workplan.instructions.is_empty() {
            graph.instruction(&plan, 1, &Leaf::Empty(empty_setup(workplan, &number)), &source_type);
        } else {
            for (position, leaf) in workplan.instructions.iter().enumerate() {
                graph.instruction(&plan, position + 1, &Leaf::Instruction(leaf), &source_type);
            }
        }
    }
    if archive.workplans.is_empty() {
        graph.instruction(&main, 1, &Leaf::Empty(empty_project(&archive.name)), &source_type);
    }
    graph.entities
}

/// The integer year of the protocol definition; every other number is a REAL.
fn record(entity: &Entity, out: &mut String) {
    out.push('#');
    out.push_str(&entity.id.to_string());
    out.push('=');
    out.push_str(&entity.name);
    out.push('(');
    for (index, value) in entity.values.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        match value {
            StepValue::Number(year) if entity.name == "APPLICATION_PROTOCOL_DEFINITION" && index == 2 => {
                out.push_str(&number_text(*year));
            }
            value => print(value, out),
        }
    }
    out.push_str(");");
}

/// `Date.toISOString()` of milliseconds since the epoch.
fn iso_timestamp(now: f64) -> Result<String, String> {
    if !now.is_finite() || now.abs() > 8.64e15 {
        return Err("Invalid time value".to_owned());
    }
    let millis = now.trunc() as i64;
    let days = millis.div_euclid(86_400_000);
    let of_day = millis.rem_euclid(86_400_000);
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    let year = if (0..=9999).contains(&year) {
        format!("{year:04}")
    } else if year < 0 {
        format!("-{:06}", -year)
    } else {
        format!("+{year:06}")
    };
    Ok(format!(
        "{year}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        of_day / 3_600_000,
        of_day / 60_000 % 60,
        of_day / 1000 % 60,
        of_day % 1000
    ))
}

/// Wraps a JSON payload and the archive's exact NC texts, dated `now` (ms since the epoch, as
/// `Date.now()`). Fails when a limit is exceeded.
pub fn encode_step_nc(archive: &StepNcArchive, payload: &Value, now: f64) -> Result<String, String> {
    let encoded = encode_base64_json(
        payload,
        PROJECT_LIMITS.snapshot_bytes,
        &format!("The project data exceeds the {} MiB limit.", PROJECT_LIMITS.snapshot_bytes / MIB),
    )?;
    // Base64 is ASCII: byte offsets are character offsets.
    let chunks: Vec<String> = encoded
        .base64
        .as_bytes()
        .chunks(CHUNK_CHARACTERS)
        .map(|chunk| String::from_utf8_lossy(chunk).into_owned())
        .collect();
    let manifest = format!(
        "{{\"encoding\":\"base64-json\",\"bytes\":{},\"checksum\":\"{}\",\"chunks\":{}}}",
        encoded.bytes,
        encoded.checksum,
        chunks.len()
    );
    let data = documentary_graph(archive, &manifest, &chunks);
    if exceeds_entity_limit(data.len()) {
        return Err(entity_limit_message());
    }
    let mut source = String::with_capacity(encoded.base64.len() + 4096);
    source.push_str("ISO-10303-21;\nHEADER;\n");
    source.push_str(&format!("FILE_DESCRIPTION(({}),'2;1');\n", quote(PROFILE)));
    source.push_str(&format!(
        "FILE_NAME({},{},(''),(''),'OpenSpindle','OpenSpindle','');\n",
        quote(&format!("{}.stpnc", archive.name)),
        quote(&iso_timestamp(now)?)
    ));
    source.push_str(&format!("FILE_SCHEMA(('{SCHEMA}'));\nENDSEC;\nDATA;\n"));
    for entity in &data {
        record(entity, &mut source);
        source.push('\n');
    }
    source.push_str("ENDSEC;\nEND-ISO-10303-21;\n");
    if exceeds_file_limit(&source) {
        return Err(file_limit_message());
    }
    Ok(source)
}

/// A Part 21 reader over the text, at a byte offset.
struct Part21Reader<'a> {
    source: &'a str,
    offset: usize,
}

impl<'a> Part21Reader<'a> {
    /// Fails with `message` and where, in UTF-16 code units as the counts them.
    fn fail<T>(&self, message: &str) -> Result<T, String> {
        let offset =
            self.source.get(..self.offset).map_or(self.offset, |before| before.encode_utf16().count());
        Err(format!("{message} (offset {offset})"))
    }

    fn malformed<T>(&self) -> Result<T, String> {
        self.fail("Malformed STEP-NC project.")
    }

    fn rest(&self) -> &'a str {
        self.source.get(self.offset..).unwrap_or("")
    }

    fn whitespace(&mut self) -> Result<(), String> {
        while self.offset < self.source.len() {
            let before = self.offset;
            for character in self.rest().chars() {
                if !is_space(character) {
                    break;
                }
                self.offset += character.len_utf8();
            }
            if self.rest().starts_with("/*") {
                match self.source.get(self.offset + 2..).and_then(|rest| rest.find("*/")) {
                    Some(end) => self.offset += 2 + end + 2,
                    None => return self.fail("Unclosed STEP comment."),
                }
            }
            if before == self.offset {
                break;
            }
        }
        Ok(())
    }

    fn take(&mut self, token: &str) -> Result<bool, String> {
        self.whitespace()?;
        if !self.rest().starts_with(token) {
            return Ok(false);
        }
        self.offset += token.len();
        Ok(true)
    }

    fn expect(&mut self, token: &str) -> Result<(), String> {
        if self.take(token)? { Ok(()) } else { self.fail(&format!("Expected {token}.")) }
    }

    /// The length of the ASCII run at the start of the rest that `accept` takes.
    fn run(&self, accept: impl Fn(usize, u8) -> bool) -> usize {
        self.rest().bytes().enumerate().take_while(|(index, byte)| accept(*index, *byte)).count()
    }

    fn identifier(&mut self) -> Result<String, String> {
        self.whitespace()?;
        let length = self.run(|index, byte| {
            byte.is_ascii_uppercase() || (index > 0 && (byte.is_ascii_digit() || byte == b'_'))
        });
        if length == 0 {
            return self.malformed();
        }
        let name = self.rest()[..length].to_owned();
        self.offset += length;
        Ok(name)
    }

    fn positive_integer(&mut self) -> Result<u64, String> {
        self.whitespace()?;
        let length = self.run(
            |index, byte| if index == 0 { (b'1'..=b'9').contains(&byte) } else { byte.is_ascii_digit() },
        );
        if length == 0 {
            return self.malformed();
        }
        let digits = &self.rest()[..length];
        self.offset += length;
        // Number.isSafeInteger: at most 2^53 − 1.
        match digits.parse::<u64>() {
            Ok(value) if value <= 9_007_199_254_740_991 => Ok(value),
            _ => self.malformed(),
        }
    }

    fn string(&mut self) -> Result<String, String> {
        self.expect("'")?;
        let bytes = self.source.as_bytes();
        let mut result = String::new();
        let mut start = self.offset;
        while self.offset < self.source.len() {
            let character = bytes[self.offset];
            if character == b'\'' {
                result.push_str(&self.source[start..self.offset]);
                self.offset += 1;
                if bytes.get(self.offset) != Some(&b'\'') {
                    return Ok(result);
                }
                result.push('\'');
                self.offset += 1;
                start = self.offset;
            } else if character == b'\\' {
                result.push_str(&self.source[start..self.offset]);
                let rest = self.rest();
                if rest.starts_with("\\\\") {
                    result.push('\\');
                    self.offset += 2;
                } else if rest.starts_with("\\X\\") {
                    let hex = bytes.get(self.offset + 3..self.offset + 5).unwrap_or_default();
                    if hex.len() != 2 || !hex.iter().all(u8::is_ascii_hexdigit) {
                        return self.fail("Invalid STEP control escape.");
                    }
                    let value = u32::from_str_radix(&String::from_utf8_lossy(hex), 16).unwrap_or(0);
                    result.extend(char::from_u32(value));
                    self.offset += 5;
                } else {
                    let kind = rest.get(..4).unwrap_or("");
                    if kind != "\\X2\\" && kind != "\\X4\\" {
                        return self.fail("Unsupported STEP string escape.");
                    }
                    let Some(end) = self.source.get(self.offset + 4..).and_then(|rest| rest.find("\\X0\\"))
                    else {
                        return self.fail("Unclosed STEP string escape.");
                    };
                    let hex = &self.source[self.offset + 4..self.offset + 4 + end];
                    let width = if kind == "\\X2\\" { 4 } else { 8 };
                    if hex.is_empty()
                        || !hex.len().is_multiple_of(width)
                        || !hex.bytes().all(|byte| byte.is_ascii_hexdigit())
                    {
                        return self.malformed();
                    }
                    for index in (0..hex.len()).step_by(width) {
                        let point = u32::from_str_radix(&hex[index..index + width], 16).unwrap_or(u32::MAX);
                        let character = char::from_u32(point).filter(|_| point >= 32 && point != 127);
                        let Some(character) = character else {
                            return self.fail("Invalid STEP Unicode code point.");
                        };
                        result.push(character);
                    }
                    self.offset += 4 + end + 4;
                }
                start = self.offset;
            } else {
                if !(32..=126).contains(&character) {
                    return self.fail("Non-ASCII character outside a STEP escape.");
                }
                self.offset += 1;
            }
        }
        self.fail("Unclosed STEP string.")
    }

    fn value(&mut self, depth: usize) -> Result<StepValue, String> {
        if depth > MAX_NESTING {
            return self.fail("STEP nesting exceeds its limit.");
        }
        self.whitespace()?;
        if self.rest().starts_with('\'') {
            return self.string().map(StepValue::Text);
        }
        if self.take("$")? {
            return Ok(StepValue::Null);
        }
        if self.take("#")? {
            return self.positive_integer().map(StepValue::Ref);
        }
        if self.take("(")? {
            let mut values = Vec::new();
            if self.take(")")? {
                return Ok(StepValue::List(values));
            }
            loop {
                if values.len() >= MAX_AGGREGATE {
                    return self.fail("STEP aggregate exceeds its limit.");
                }
                values.push(self.value(depth + 1)?);
                if !self.take(",")? {
                    break;
                }
            }
            self.expect(")")?;
            return Ok(StepValue::List(values));
        }
        let length = number_length(self.rest().as_bytes());
        let number = parse_number(&self.rest()[..length]);
        if length == 0 || !number.is_finite() {
            return self.malformed();
        }
        self.offset += length;
        Ok(StepValue::Number(number))
    }

    fn record(&mut self) -> Result<(String, Vec<StepValue>), String> {
        let name = self.identifier()?;
        let StepValue::List(values) = self.value(0)? else { return self.malformed() };
        self.expect(";")?;
        Ok((name, values))
    }
}

/// The length of `[+-]?(?:\d+\.?\d*|\.\d+)(?:[Ee][+-]?\d+)?` at the start of `bytes`; 0 for none.
fn number_length(bytes: &[u8]) -> usize {
    let digits = |from: usize| {
        bytes.get(from..).map_or(0, |rest| rest.iter().take_while(|b| b.is_ascii_digit()).count())
    };
    let mut at = usize::from(matches!(bytes.first(), Some(b'+' | b'-')));
    let whole = digits(at);
    if whole > 0 {
        at += whole;
        if bytes.get(at) == Some(&b'.') {
            at += 1;
            at += digits(at);
        }
    } else {
        if bytes.get(at) != Some(&b'.') {
            return 0;
        }
        let fraction = digits(at + 1);
        if fraction == 0 {
            return 0;
        }
        at += 1 + fraction;
    }
    if matches!(bytes.get(at), Some(b'E' | b'e')) {
        let sign = usize::from(matches!(bytes.get(at + 1), Some(b'+' | b'-')));
        let exponent = digits(at + 1 + sign);
        if exponent > 0 {
            at += 1 + sign + exponent;
        }
    }
    at
}

/// A list of one or more strings.
fn strings(value: Option<&StepValue>) -> bool {
    matches!(value, Some(StepValue::List(items)) if !items.is_empty() && items.iter().all(|item| matches!(item, StepValue::Text(_))))
}

fn is_text(value: Option<&StepValue>, expected: &str) -> bool {
    matches!(value, Some(StepValue::Text(text)) if text == expected)
}

/// FILE_DESCRIPTION, FILE_NAME and FILE_SCHEMA, in that order.
fn header_matches(header: &[(String, Vec<StepValue>)]) -> bool {
    let [(description, description_values), (name, name_values), (schema, schema_values)] = header else {
        return false;
    };
    let one = |value: Option<&StepValue>, expected: &str| matches!(value, Some(StepValue::List(items)) if items.len() == 1 && is_text(items.first(), expected));
    let all_text = |values: &[StepValue], indexes: &[usize]| {
        indexes.iter().all(|index| matches!(values.get(*index), Some(StepValue::Text(_))))
    };
    description == "FILE_DESCRIPTION"
        && description_values.len() == 2
        && one(description_values.first(), PROFILE)
        && is_text(description_values.get(1), "2;1")
        && name == "FILE_NAME"
        && name_values.len() == 7
        && all_text(name_values, &[0, 1, 4, 5, 6])
        && strings(name_values.get(2))
        && strings(name_values.get(3))
        && schema == "FILE_SCHEMA"
        && schema_values.len() == 1
        && one(schema_values.first(), SCHEMA)
}

/// The payload's manifest text and base64 chunks, integrity not yet checked.
fn payload_text(data: &[Entity]) -> Result<(String, Vec<String>), String> {
    let by_id: HashMap<u64, &Entity> = data.iter().map(|item| (item.id, item)).collect();
    let dereference = |value: Option<&StepValue>| match value {
        Some(StepValue::Ref(id)) => by_id.get(id).copied(),
        _ => None,
    };
    let properties: Vec<&Entity> = data
        .iter()
        .filter(|item| item.name == "ACTION_PROPERTY" && is_text(item.values.first(), "openspindle:project"))
        .collect();
    let [property] = properties.as_slice() else {
        return Err("STEP-NC project metadata is missing or duplicated.".to_owned());
    };
    let links: Vec<&Entity> = data
        .iter()
        .filter(|item| {
            item.name == "ACTION_PROPERTY_REPRESENTATION"
                && dereference(item.values.get(2)).is_some_and(|linked| linked.id == property.id)
        })
        .collect();
    let representation = match links.as_slice() {
        [link] => dereference(link.values.get(3)),
        _ => None,
    };
    let Some(StepValue::List(references)) = representation
        .filter(|representation| representation.name == "REPRESENTATION")
        .and_then(|representation| representation.values.get(1))
    else {
        return Err("STEP-NC project metadata is not linked correctly.".to_owned());
    };
    let mut items: Vec<(&str, &str)> = Vec::with_capacity(references.len());
    for reference in references {
        let item = dereference(Some(reference));
        match item.map(|item| (item.name.as_str(), item.values.as_slice())) {
            Some(("DESCRIPTIVE_REPRESENTATION_ITEM", [StepValue::Text(name), StepValue::Text(value)])) => {
                items.push((name, value));
            }
            _ => return Err("STEP-NC project metadata is malformed.".to_owned()),
        }
    }
    let Some(((manifest_name, manifest), chunk_items)) = items.split_first() else {
        return Err("Missing STEP-NC project manifest.".to_owned());
    };
    if *manifest_name != "openspindle:project:manifest" {
        return Err("Missing STEP-NC project manifest.".to_owned());
    }
    let mut chunks = Vec::with_capacity(chunk_items.len());
    for (index, (name, chunk)) in chunk_items.iter().enumerate() {
        if *name != format!("openspindle:project:chunk:{index:06}")
            || !is_base64_chunk(chunk)
            || chunk.len() > CHUNK_CHARACTERS
        {
            return Err("STEP-NC project chunks are missing or out of order.".to_owned());
        }
        chunks.push((*chunk).to_owned());
    }
    Ok(((*manifest).to_owned(), chunks))
}

/// `^[A-Za-z0-9+/]+={0,2}$`.
fn is_base64_chunk(chunk: &str) -> bool {
    let data = chunk.trim_end_matches('=');
    chunk.len() - data.len() <= 2
        && !data.is_empty()
        && data.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'+' || byte == b'/')
}

/// A manifest's integer field, as `z.int()` reads it.
fn integer(value: Option<&Value>) -> Option<f64> {
    let number = value?.as_f64()?;
    (number.fract() == 0.0 && number.abs() <= 9_007_199_254_740_991.0).then_some(number)
}

/// The manifest's byte count and checksum, for a manifest of `chunks` chunks.
fn read_manifest(text: &str, chunks: usize) -> Result<(usize, String), String> {
    let value: Value =
        serde_json::from_str(text).map_err(|_| "STEP-NC project manifest is corrupted.".to_owned())?;
    let invalid = || "STEP-NC project manifest is invalid.".to_owned();
    let map = value.as_object().ok_or_else(invalid)?;
    let known = ["encoding", "bytes", "checksum", "chunks"];
    if !map.keys().all(|key| known.contains(&key.as_str()))
        || map.get("encoding").and_then(Value::as_str) != Some("base64-json")
    {
        return Err(invalid());
    }
    let bytes = integer(map.get("bytes"))
        .filter(|bytes| *bytes > 0.0 && *bytes <= PROJECT_LIMITS.snapshot_bytes as f64);
    let checksum = map.get("checksum").and_then(Value::as_str).filter(|checksum| {
        checksum.len() == 8
            && checksum.bytes().all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    });
    let count = integer(map.get("chunks")).filter(|count| *count > 0.0 && *count <= MAX_CHUNKS as f64);
    match (bytes, checksum, count) {
        (Some(bytes), Some(checksum), Some(count)) if count as usize == chunks => {
            Ok((bytes as usize, checksum.to_owned()))
        }
        _ => Err(invalid()),
    }
}

/// The NC the file attaches to each instruction, by instruction id: the writer adds an
/// instruction's source document and then its nc-source item. The graph check that follows
/// refuses anything this reads wrongly.
fn attached_sources(entities: &[Entity]) -> HashMap<String, String> {
    let mut sources = HashMap::new();
    for (entity, next) in entities.iter().zip(entities.iter().skip(1)) {
        let (Some(StepValue::Text(document_id)), Some(StepValue::Text(nc))) =
            (entity.values.first(), next.values.get(1))
        else {
            continue;
        };
        if entity.name == "DOCUMENT"
            && next.name == "DESCRIPTIVE_REPRESENTATION_ITEM"
            && is_text(next.values.first(), "nc-source")
            && let Some(id) = document_id.strip_suffix(SOURCE_SUFFIX)
        {
            sources.insert(id.to_owned(), nc.clone());
        }
    }
    sources
}

/// Opens a container: checks the profile, limits and payload integrity, lets `restore` validate
/// the payload and describe its archive (with the NC the file attaches to each instruction),
/// then requires the file's graph to be exactly that archive's. Fails with a user-facing message
/// when anything differs.
pub fn decode_step_nc<T>(
    contents: &str,
    restore: impl FnOnce(Value, &HashMap<String, String>) -> Result<RestoredPayload<T>, String>,
) -> Result<T, String> {
    if exceeds_file_limit(contents) {
        return Err(file_limit_message());
    }
    let source = contents.strip_prefix('\u{feff}').unwrap_or(contents);
    let mut reader = Part21Reader { source, offset: 0 };
    reader.expect("ISO-10303-21;")?;
    reader.expect("HEADER;")?;
    let header = [reader.record()?, reader.record()?, reader.record()?];
    if !header_matches(&header) {
        return Err("This is not an OpenSpindle STEP-NC project. General CAD STEP and third-party STEP-NC import are not supported.".to_owned());
    }
    reader.expect("ENDSEC;")?;
    reader.expect("DATA;")?;
    let mut data = Vec::new();
    let mut ids = HashSet::new();
    while !reader.take("ENDSEC;")? {
        if exceeds_entity_limit(data.len() + 1) {
            return reader.fail(&entity_limit_message());
        }
        reader.expect("#")?;
        let id = reader.positive_integer()?;
        reader.expect("=")?;
        if !ids.insert(id) {
            return reader.fail("Duplicate STEP entity identifier.");
        }
        let (name, values) = reader.record()?;
        data.push(Entity { id, name, values });
    }
    reader.expect("END-ISO-10303-21;")?;
    reader.whitespace()?;
    if reader.offset != reader.source.len() {
        return reader.fail("Unexpected data after the STEP-NC project.");
    }
    let (manifest_text, chunks) = payload_text(&data)?;
    let (bytes, checksum) = read_manifest(&manifest_text, chunks.len())?;
    let payload = decode_base64_json(&Base64Json { base64: chunks.concat(), bytes, checksum })
        .map_err(|_| "STEP-NC project data is corrupted.".to_owned())?;
    data.sort_by_key(|entity| entity.id);
    let restored = restore(payload, &attached_sources(&data))?;
    // This profile accepts only its documented graph. No unrecognised executable is silently
    // ignored.
    let expected = documentary_graph(&restored.archive, &manifest_text, &chunks);
    if data != expected {
        return Err(
            "The STEP-NC structure or NC source differs from the saved OpenSpindle project metadata."
                .to_owned(),
        );
    }
    Ok(restored.value)
}
