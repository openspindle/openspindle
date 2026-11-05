//! What the user should see about a setup: errors and warnings, what each is
//! about, where it is on the bed and in the program, and the fix the UI offers.

use std::collections::HashMap;

use openspindle_reasons::Reason;
use openspindle_rules::RuleLines;
use serde::{Deserialize, Serialize};

use openspindle_nc::gcode::Point3;

/// Errors block Run and NC export; warnings do not.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Error,
    Warning,
}

/// How a program rule's fix changes an operation's NC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RuleFixResolution {
    Drop,
    Replace,
}

/// A fix the UI can offer next to a diagnostic.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", rename_all_fields = "camelCase")]
pub enum QuickFix {
    /// Records the work origin as set up on the machine ("I set it up on the machine").
    ConfirmDatum,
    AssignTool {
        tool_number: Option<i64>,
    },
    ReadAnchors,
    /// The height map the connected machine applies, with its work Z.
    ShowHeightMap,
    EditOperation {
        operation_id: String,
    },
    /// Changes an operation's NC as one of its machine's program rules offers (`ProgramFix`).
    ResolveRule {
        operation_id: String,
        rule: String,
        resolution: RuleFixResolution,
    },
    /// Dismisses one of the setup's notices ("Mark as reviewed").
    DismissNotice {
        notice_id: String,
    },
    /// Puts a fixture back where its program's setup placed it ("Put it back where its program has
    /// it": its relation there, `Occurrence::imported`).
    FixtureFromProgram {
        fixture: String,
    },
}

/// A part of the setup's assembly.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AssemblyPart {
    WorkOrigin,
}

/// What a diagnostic is about: what the UI leads to from it, and counts it under.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", rename_all_fields = "camelCase")]
pub enum Subject {
    /// The setup as a whole: its program, rather than one of its operations.
    Setup,
    /// A part of the setup's assembly: its work origin.
    Assembly { part: AssemblyPart },
    /// One of the setup's operations.
    Operation { operation_id: String },
    /// An entry of the setup's tool table, by its number; None is the implicit tool's.
    Tool { number: Option<i64> },
}

pub const SETUP_SUBJECT: Subject = Subject::Setup;

pub const WORK_ORIGIN_SUBJECT: Subject = Subject::Assembly { part: AssemblyPart::WorkOrigin };

pub fn operation_subject(operation_id: &str) -> Subject {
    Subject::Operation { operation_id: operation_id.to_owned() }
}

pub fn tool_subject(number: Option<i64>) -> Subject {
    Subject::Tool { number }
}

/// Where a diagnostic is on its setup's bed, in table coordinates: what the 3D view marks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Place {
    /// A point on the setup's bed, such as where a probe starts.
    Point { at: Point3 },
    /// A line through points on the bed, such as where a probe comes down; never empty.
    Path { points: Vec<Point3> },
    /// The box between two corners on the bed, flat when their Z is the same, such as a probe
    /// grid.
    Area { min: Point3, max: Point3 },
}

/// Something about a setup the user should see: what it is about, and where it is when it has a
/// place on the bed or in the program. Errors block Run and NC export; warnings do not.
/// Compilation reports problems this way instead of throwing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Diagnostic {
    pub severity: Severity,
    pub code: String,
    pub message: Reason,
    /// What resolves it where its fix does not, in words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub advice: Option<String>,
    pub subject: Subject,
    /// Where it is on the setup's bed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub places: Option<Vec<Place>>,
    /// The lines of the compiled program it concerns.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lines: Option<Vec<RuleLines>>,
    /// 1-based line, when known: in the operation's own NC for an operation's diagnostic, else in
    /// the compiled program.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fix: Option<QuickFix>,
}

impl AsRef<Diagnostic> for Diagnostic {
    fn as_ref(&self) -> &Diagnostic {
        self
    }
}

/// A diagnostic but its severity, code and message.
#[derive(Debug, Clone, PartialEq)]
pub struct DiagnosticDetails {
    pub advice: Option<String>,
    pub subject: Subject,
    pub places: Option<Vec<Place>>,
    pub lines: Option<Vec<RuleLines>>,
    pub line: Option<u64>,
    pub fix: Option<QuickFix>,
}

impl DiagnosticDetails {
    /// Details of a diagnostic about `subject` and nothing more.
    pub fn about(subject: Subject) -> Self {
        Self { advice: None, subject, places: None, lines: None, line: None, fix: None }
    }
}

fn diagnostic(
    severity: Severity,
    code: impl Into<String>,
    message: impl Into<Reason>,
    details: DiagnosticDetails,
) -> Diagnostic {
    let DiagnosticDetails { advice, subject, places, lines, line, fix } = details;
    Diagnostic {
        severity,
        code: code.into(),
        message: message.into(),
        advice,
        subject,
        places,
        lines,
        line,
        fix,
    }
}

pub fn error(code: impl Into<String>, message: impl Into<Reason>, details: DiagnosticDetails) -> Diagnostic {
    diagnostic(Severity::Error, code, message, details)
}

pub fn warning(
    code: impl Into<String>,
    message: impl Into<Reason>,
    details: DiagnosticDetails,
) -> Diagnostic {
    diagnostic(Severity::Warning, code, message, details)
}

/// The diagnostics that block Run and NC export: the errors.
pub fn blocking<T: AsRef<Diagnostic> + Clone>(diagnostics: &[T]) -> Vec<T> {
    diagnostics.iter().filter(|diagnostic| diagnostic.as_ref().severity == Severity::Error).cloned().collect()
}

/// The operation a diagnostic is about; None when it is about something else.
pub fn diagnostic_operation(diagnostic: &Diagnostic) -> Option<&str> {
    match &diagnostic.subject {
        Subject::Operation { operation_id } => Some(operation_id),
        _ => None,
    }
}

fn subject_key(subject: &Subject) -> String {
    match subject {
        Subject::Setup => "setup".to_owned(),
        Subject::Assembly { part: AssemblyPart::WorkOrigin } => "setup:work-origin".to_owned(),
        Subject::Operation { operation_id } => format!("operation:{operation_id}"),
        Subject::Tool { number: Some(number) } => format!("tool:{number}"),
        Subject::Tool { number: None } => "tool:implicit".to_owned(),
    }
}

/// A diagnostic and the key it keeps while it stays, through edits that change its message.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KeyedDiagnostic<T = Diagnostic> {
    pub key: String,
    pub diagnostic: T,
}

/// Keys a list's diagnostics by their code and subject, numbered where a subject has a code more
/// than once. Any list holding all of a subject's diagnostics, such as an operation's part of its
/// setup's, keys them alike.
pub fn key_diagnostics<T: AsRef<Diagnostic> + Clone>(diagnostics: &[T]) -> Vec<KeyedDiagnostic<T>> {
    let mut seen: HashMap<String, usize> = HashMap::new();
    diagnostics
        .iter()
        .map(|item| {
            let diagnostic = item.as_ref();
            let key = format!("{}|{}", diagnostic.code, subject_key(&diagnostic.subject));
            let count = seen.entry(key.clone()).or_insert(0);
            let keyed = if *count > 0 { format!("{key}|{count}") } else { key };
            *count += 1;
            KeyedDiagnostic { key: keyed, diagnostic: item.clone() }
        })
        .collect()
}

/// What a check finds before it is known what the finding is about, such as what stops an
/// operation's NC being generated, which its caller makes a diagnostic.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Issue<C = String> {
    pub severity: Severity,
    pub code: C,
    /// Why, as the views word it.
    pub message: Reason,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub places: Option<Vec<Place>>,
}

impl<C> Issue<C> {
    pub fn new(severity: Severity, code: C, message: impl Into<Reason>) -> Self {
        Self { severity, code, message: message.into(), places: None }
    }

    pub fn error(code: C, message: impl Into<Reason>) -> Self {
        Self::new(Severity::Error, code, message)
    }

    pub fn warning(code: C, message: impl Into<Reason>) -> Self {
        Self::new(Severity::Warning, code, message)
    }

    /// The issue with where it is on the bed.
    pub fn with_places(self, places: Vec<Place>) -> Self {
        Self { places: Some(places), ..self }
    }
}

/// The issues of one family of codes: `let probe_error =
/// issue_of::<OriginIssueCode>(Severity::Error)`, called with a code, a message and any places.
pub fn issue_of<C>(severity: Severity) -> impl Fn(C, Reason, Option<Vec<Place>>) -> Issue<C> {
    move |code, message, places| Issue { severity, code, message, places }
}
