//! The conversion core's vocabulary: the KiCad exports it recognizes and the
//! pcb2gcode parameters it accepts. The PCB feature and the native converter share these
//! definitions.
//!
//! The module's `inputs`, `parameters` and `LIMITS` values are the statics `INPUTS`, `PARAMETERS`
//! and `LIMITS`; they serialize as the module's objects do.

use std::sync::LazyLock;

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum GroupId {
    Board,
    Isolation,
    Mask,
    Drilling,
    Outline,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum InputId {
    Front,
    Back,
    FrontMask,
    BackMask,
    Outline,
    Drill,
}

impl InputId {
    /// As files and operations name the role: "front-mask".
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Front => "front",
            Self::Back => "back",
            Self::FrontMask => "front-mask",
            Self::BackMask => "back-mask",
            Self::Outline => "outline",
            Self::Drill => "drill",
        }
    }
}

/// How a drill operation makes its holes: one drill per size, or one end mill for all.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum DrillMethod {
    Drill,
    Mill,
}

/// Case-insensitive literal rules that tell an input: content markers first, then file names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InputDetect {
    pub suffixes: &'static [&'static str],
    pub content_includes_all: &'static [&'static str],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InputDefinition {
    pub id: InputId,
    pub label: &'static str,
    /// Comma-separated file extensions.
    pub accept: &'static str,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub multiple: bool,
    pub detect: InputDetect,
}

/// One of a select parameter's options.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct SelectOption {
    pub value: &'static str,
}

/// What a parameter's value is, with its default and range.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum ParameterKind {
    Number {
        default: f64,
        min: f64,
        max: f64,
        step: f64,
        #[serde(skip_serializing_if = "Option::is_none")]
        unit: Option<&'static str>,
    },
    Boolean {
        default: bool,
    },
    Select {
        default: &'static str,
        options: &'static [SelectOption],
    },
}

/// A pcb2gcode parameter the converter accepts.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct ParameterDefinition {
    pub id: &'static str,
    #[serde(flatten)]
    pub kind: ParameterKind,
    pub group: GroupId,
    /// The only drill method that uses this value; without one, every method does.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub method: Option<DrillMethod>,
}

/// The group a parameter is shown in.
fn parameter_group(id: &str) -> GroupId {
    match id {
        "zsafe" | "zchange" | "mirrorAxis" | "zeroStart" => GroupId::Board,
        "zwork" | "millDiameter" | "isolationWidth" | "millFeed" | "millVertfeed" | "millSpeed" => {
            GroupId::Isolation
        }
        "maskDepth" | "maskDiameter" | "maskFeed" | "maskVertfeed" | "maskSpeed" | "maskStepover"
        | "maskPasses" | "maskEdgePasses" | "maskLeadRadius" => GroupId::Mask,
        "drillMethod" | "zdrill" | "milldrillDiameter" | "milldrillInfeed" | "milldrillFeed"
        | "drillFeed" | "drillSpeed" | "drillSide" => GroupId::Drilling,
        _ => GroupId::Outline,
    }
}

/// Drilling values only one drill method uses; the others apply to both.
fn parameter_method(id: &str) -> Option<DrillMethod> {
    matches!(id, "milldrillDiameter" | "milldrillInfeed" | "milldrillFeed").then_some(DrillMethod::Mill)
}

pub static INPUTS: [InputDefinition; 6] = [
    InputDefinition {
        id: InputId::Front,
        label: "Front",
        accept: ".gbr,.ger,.gtl",
        multiple: false,
        detect: InputDetect {
            suffixes: &["f_cu.gbr", "f.cu.gbr", "f_cu.ger", "f.cu.ger", ".gtl"],
            content_includes_all: &["TF.FileFunction,Copper", ",Top"],
        },
    },
    InputDefinition {
        id: InputId::Back,
        label: "Back",
        accept: ".gbr,.ger,.gbl",
        multiple: false,
        detect: InputDetect {
            suffixes: &["b_cu.gbr", "b.cu.gbr", "b_cu.ger", "b.cu.ger", ".gbl"],
            content_includes_all: &["TF.FileFunction,Copper", ",Bot"],
        },
    },
    InputDefinition {
        id: InputId::FrontMask,
        label: "Front Mask",
        accept: ".gbr,.ger,.gts",
        multiple: false,
        detect: InputDetect {
            suffixes: &["f_mask.gbr", "f.mask.gbr", "f_mask.ger", "f.mask.ger", ".gts"],
            content_includes_all: &["TF.FileFunction,Soldermask", ",Top"],
        },
    },
    InputDefinition {
        id: InputId::BackMask,
        label: "Back Mask",
        accept: ".gbr,.ger,.gbs",
        multiple: false,
        detect: InputDetect {
            suffixes: &["b_mask.gbr", "b.mask.gbr", "b_mask.ger", "b.mask.ger", ".gbs"],
            content_includes_all: &["TF.FileFunction,Soldermask", ",Bot"],
        },
    },
    InputDefinition {
        id: InputId::Outline,
        label: "Outline",
        accept: ".gbr,.ger,.gko,.gm1",
        multiple: false,
        detect: InputDetect {
            suffixes: &["edge_cuts.gbr", "edge.cuts.gbr", "edge_cuts.ger", "edge.cuts.ger", ".gko", ".gm1"],
            content_includes_all: &["TF.FileFunction,Profile"],
        },
    },
    InputDefinition {
        id: InputId::Drill,
        label: "Drill",
        accept: ".drl,.xln,.txt",
        multiple: true,
        detect: InputDetect { suffixes: &[".drl", ".xln"], content_includes_all: &["M48"] },
    },
];

/// Whether `text` holds `needle` (ASCII), ignoring ASCII case, as a literal `/needle/i` finds it.
pub(crate) fn contains_ignore_ascii_case(text: &str, needle: &str) -> bool {
    let needle = needle.as_bytes();
    needle.is_empty()
        || text.as_bytes().windows(needle.len()).any(|window| window.eq_ignore_ascii_case(needle))
}

/// Whether a file is an Excellon drill file rather than a Gerber: Gerbers state their
/// coordinate format (%FS), drill files start with M48 or have a drill extension. Only a
/// drill file makes Drill and Mill drill operations, only a Gerber the others: pcb2gcode
/// crashes on a Gerber given as a drill file.
pub fn is_drill_file(name: &str, content: &str) -> bool {
    if contains_ignore_ascii_case(content, "%FS") {
        return false;
    }
    if contains_ignore_ascii_case(content, "M48") {
        return true;
    }
    let lower = name.to_lowercase();
    INPUTS[5].detect.suffixes.iter().any(|suffix| lower.ends_with(suffix))
}

const fn number(
    id: &'static str,
    default: f64,
    min: f64,
    max: f64,
    step: f64,
    unit: Option<&'static str>,
) -> (&'static str, ParameterKind) {
    (id, ParameterKind::Number { default, min, max, step, unit })
}

const SIDES: [SelectOption; 2] = [SelectOption { value: "front" }, SelectOption { value: "back" }];

const fn side(id: &'static str) -> (&'static str, ParameterKind) {
    (id, ParameterKind::Select { default: "front", options: &SIDES })
}

const MM: Option<&str> = Some("mm");
const MM_MIN: Option<&str> = Some("mm/min");
const RPM: Option<&str> = Some("rpm");

pub static PARAMETERS: LazyLock<Vec<ParameterDefinition>> = LazyLock::new(|| {
    [
        number("zsafe", 2.0, 0.1, 100.0, 0.1, MM),
        number("zchange", 10.0, 0.1, 100.0, 0.1, MM),
        number("zwork", -0.05, -2.0, -0.001, 0.001, MM),
        number("millDiameter", 0.2, 0.01, 10.0, 0.000001, MM),
        number("isolationWidth", 0.2, 0.0, 10.0, 0.01, MM),
        number("millFeed", 120.0, 1.0, 10000.0, 1.0, MM_MIN),
        number("millVertfeed", 60.0, 1.0, 10000.0, 1.0, MM_MIN),
        number("millSpeed", 12000.0, 1.0, 100000.0, 1.0, RPM),
        number("maskDepth", -0.02, -2.0, -0.001, 0.001, MM),
        number("maskDiameter", 0.2, 0.01, 10.0, 0.000001, MM),
        number("maskFeed", 120.0, 1.0, 10000.0, 1.0, MM_MIN),
        number("maskVertfeed", 60.0, 1.0, 10000.0, 1.0, MM_MIN),
        number("maskSpeed", 12000.0, 1.0, 100000.0, 1.0, RPM),
        number("maskStepover", 50.0, 1.0, 50.0, 1.0, Some("%")),
        // How many times each opening is cleared: every ring goes round that many times.
        number("maskPasses", 1.0, 1.0, 10.0, 1.0, None),
        // The outermost pass only grazes the opening's edge: going round it again clears the edge
        // about as soon as the rest of the opening. Per pass.
        number("maskEdgePasses", 2.0, 1.0, 6.0, 1.0, None),
        // The vertical arc the tool leads in to depth on along each pass, and out again: a larger
        // radius comes down more gently over a longer stretch.
        number("maskLeadRadius", 5.0, 0.1, 100.0, 0.1, MM),
        // Drill plunges one drill per hole size; Mill makes every hole with one end mill,
        // circling those wider than it (pcb2gcode's milldrill).
        (
            "drillMethod",
            ParameterKind::Select {
                default: "drill",
                options: &[SelectOption { value: "drill" }, SelectOption { value: "mill" }],
            },
        ),
        number("zdrill", -1.8, -20.0, -0.01, 0.01, MM),
        number("milldrillDiameter", 0.8, 0.01, 20.0, 0.000001, MM),
        number("milldrillInfeed", 0.3, 0.01, 10.0, 0.01, MM),
        number("milldrillFeed", 120.0, 1.0, 10000.0, 1.0, MM_MIN),
        number("drillFeed", 80.0, 1.0, 10000.0, 1.0, MM_MIN),
        number("drillSpeed", 12000.0, 1.0, 100000.0, 1.0, RPM),
        side("drillSide"),
        number("zcut", -1.8, -20.0, -0.01, 0.01, MM),
        number("cutterDiameter", 1.0, 0.01, 20.0, 0.000001, MM),
        number("cutInfeed", 0.3, 0.01, 10.0, 0.01, MM),
        number("cutFeed", 100.0, 1.0, 10000.0, 1.0, MM_MIN),
        number("cutVertfeed", 60.0, 1.0, 10000.0, 1.0, MM_MIN),
        number("cutSpeed", 12000.0, 1.0, 100000.0, 1.0, RPM),
        side("cutSide"),
        number("bridges", 1.0, 0.0, 20.0, 0.1, MM),
        number("bridgesnum", 4.0, 0.0, 32.0, 1.0, None),
        number("zbridges", -1.0, -20.0, 0.0, 0.01, MM),
        number("mirrorAxis", 0.0, -1000.0, 1000.0, 0.01, MM),
        ("zeroStart", ParameterKind::Boolean { default: false }),
    ]
    .into_iter()
    .map(|(id, kind)| ParameterDefinition {
        id,
        kind,
        group: parameter_group(id),
        method: parameter_method(id),
    })
    .collect()
});

/// What the converter takes and makes at most: bytes, files and milliseconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Limits {
    pub input_file: usize,
    pub input_total: usize,
    pub output_file: usize,
    pub output_total: usize,
    pub output_count: usize,
    pub log: usize,
    pub timeout: u64,
}

pub const LIMITS: Limits = Limits {
    input_file: 8 * 1024 * 1024,
    input_total: 16 * 1024 * 1024,
    output_file: 8 * 1024 * 1024,
    output_total: 20 * 1024 * 1024,
    output_count: 64,
    log: 64 * 1024,
    timeout: 120_000,
};
