//! What the app tells the user as data its views word: why a request is refused or not
//! available now (`Reason`), what is wrong with an operation's parameter (`ParamIssue`), by the
//! key its editor knows it by (`ParamKey`). Present words them; nothing here is a sentence of
//! its own.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod project;
pub use project::ProjectReason;

mod flow;
pub use flow::FlowReason;

mod machine;
pub use machine::MachineReason;

mod agent;
pub use agent::{AgentReason, ApprovalExpiry};

mod pcb;
pub use pcb::PcbReason;

mod fusion;
pub use fusion::FusionReason;

mod library;
pub use library::LibraryReason;

mod report;
pub use report::ReportReason;

mod import;
pub use import::ImportReason;

mod progress;
pub use progress::ProgressReason;

mod notification;
pub use notification::NotificationReason;

use serde::{Deserialize, Serialize};

/// Why a request is refused or not available now: a sentence as an engine or the machine wrote
/// it, what is wrong with a parameter's value, or either as a run's step or what it is about says it. On
/// the wire a sentence is its text.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Reason {
    Text(String),
    Param(Box<ParamIssue>),
    /// A run's step, numbered from 1, holds the run back for `reason`.
    Step {
        step: usize,
        reason: Box<Reason>,
    },
    /// What `name` names (a check, an operation) is held back for `reason`.
    About {
        name: String,
        reason: Box<Reason>,
    },
    Progress(ProgressReason),
    Import(ImportReason),
    Report(ReportReason),
    Library(LibraryReason),
    Fusion(FusionReason),
    Pcb(PcbReason),
    Agent(AgentReason),
    Project(ProjectReason),
    Flow(FlowReason),
    Machine(MachineReason),
    Notification(NotificationReason),
}

/// How a view words a reason, as a client is shown it: the composition hands present's to the
/// boundaries that answer clients.
pub type Words = fn(&Reason) -> String;

impl From<MachineReason> for Reason {
    fn from(reason: MachineReason) -> Self {
        Self::Machine(reason)
    }
}

impl From<FlowReason> for Reason {
    fn from(reason: FlowReason) -> Self {
        Self::Flow(reason)
    }
}

impl From<NotificationReason> for Reason {
    fn from(reason: NotificationReason) -> Self {
        Self::Notification(reason)
    }
}

impl From<ProjectReason> for Reason {
    fn from(reason: ProjectReason) -> Self {
        Self::Project(reason)
    }
}

impl From<AgentReason> for Reason {
    fn from(reason: AgentReason) -> Self {
        Self::Agent(reason)
    }
}

impl From<PcbReason> for Reason {
    fn from(reason: PcbReason) -> Self {
        Self::Pcb(reason)
    }
}

impl From<FusionReason> for Reason {
    fn from(reason: FusionReason) -> Self {
        Self::Fusion(reason)
    }
}

impl From<LibraryReason> for Reason {
    fn from(reason: LibraryReason) -> Self {
        Self::Library(reason)
    }
}

impl From<ReportReason> for Reason {
    fn from(reason: ReportReason) -> Self {
        Self::Report(reason)
    }
}

impl From<ImportReason> for Reason {
    fn from(reason: ImportReason) -> Self {
        Self::Import(reason)
    }
}

impl From<ProgressReason> for Reason {
    fn from(reason: ProgressReason) -> Self {
        Self::Progress(reason)
    }
}

impl From<String> for Reason {
    fn from(text: String) -> Self {
        Self::Text(text)
    }
}

impl From<&str> for Reason {
    fn from(text: &str) -> Self {
        Self::Text(text.to_owned())
    }
}

impl From<&String> for Reason {
    fn from(text: &String) -> Self {
        Self::Text(text.clone())
    }
}

impl From<ParamIssue> for Reason {
    fn from(issue: ParamIssue) -> Self {
        Self::Param(Box::new(issue))
    }
}

/// What is wrong with an operation's parameter's value.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParamIssue {
    pub key: ParamKey,
    pub kind: ParamIssueKind,
}

/// How a parameter's value is wrong.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum ParamIssueKind {
    /// No number where one is required.
    Required,
    /// Not a whole number where only whole numbers go.
    NotWhole,
    /// Outside its range: below `min` or above `max`, in `unit` ("mm", "mm/min").
    OutOfRange { min: Option<f64>, max: Option<f64>, unit: Option<String> },
    /// Not a multiple of its step from its minimum.
    Step { step: f64 },
    /// Not one of its choices.
    NotAChoice,
    /// Not a value of its kind.
    NotAValue,
    /// It cannot be changed now.
    Locked { reason: LockReason },
}

/// Why an operation's parameter cannot be changed now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "reason", rename_all = "camelCase")]
pub enum LockReason {
    /// The setup has no stock to take it from.
    NoStock,
    /// The setup's machine has no stored anchors to center from.
    NoAnchors,
    /// The method that runs the probing always writes the work offset, as it says why.
    WorkOffsetForced(String),
    /// A PCB operation's settings wait for its tool.
    NoTool,
}

/// The keys of the parameters an operation's editor shows, each with its text on the wire.
macro_rules! param_keys {
    ($($variant:ident = $text:literal,)*) => {
        /// Which parameter of an operation an editor row is: a field of its source, an action
        /// (Fit grid, Center), one traced edge, or a PCB operation's pcb2gcode option. On the wire
        /// it is its text: "grid.width", "outline.edge.2", "pcb.millingDepth".
        #[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum ParamKey {
            $($variant,)*
            /// One traced edge, by its index: Apply removes it.
            OutlineEdge(usize),
            /// A PCB operation's parameter, by its pcb2gcode option name.
            Pcb(String),
        }

        impl ParamKey {
            /// Its text on the wire.
            pub fn text(&self) -> String {
                match self {
                    $(Self::$variant => $text.to_owned(),)*
                    Self::OutlineEdge(index) => format!("outline.edge.{index}"),
                    Self::Pcb(option) => format!("pcb.{option}"),
                }
            }

            /// The key with that text; None for text no key has.
            pub fn parse(text: &str) -> Option<Self> {
                match text {
                    $($text => Some(Self::$variant),)*
                    _ => {
                        if let Some(index) = text.strip_prefix("outline.edge.") {
                            return index.parse().ok().map(Self::OutlineEdge);
                        }
                        text.strip_prefix("pcb.").filter(|option| !option.is_empty()).map(|option| Self::Pcb(option.to_owned()))
                    }
                }
            }
        }
    };
}

param_keys! {
    FilePark = "file.park",
    ProbingStrategy = "probing.strategy",
    ProbingProbe = "probing.probe",
    SingleSurfaceProbeTravel = "singleSurface.probeTravel",
    SingleSurfaceClearance = "singleSurface.clearance",
    SingleSurfaceCenter = "singleSurface.center",
    SingleSurfaceOverrideWcs = "singleSurface.overrideWcs",
    OriginOverrideWcs = "origin.overrideWcs",
    OriginCorner = "origin.corner",
    OriginDatum = "origin.datum",
    OriginAxes = "origin.axes",
    OriginDistanceX = "origin.distanceX",
    OriginDistanceY = "origin.distanceY",
    OriginDepth = "origin.depth",
    GridFit = "grid.fit",
    GridWidth = "grid.width",
    GridDepth = "grid.depth",
    GridColumns = "grid.columns",
    GridRows = "grid.rows",
    GridClearance = "grid.clearance",
    GridReview = "grid.review",
    OutlineTarget = "outline.target",
    OutlineStockOutline = "outline.stockOutline",
    OutlineEdges = "outline.edges",
    OutlineTravelZ = "outline.travelZ",
    OutlineFeed = "outline.feed",
    OutlinePause = "outline.pause",
    InspectionEdge = "inspection.edge",
    InspectionFeature = "inspection.feature",
    InspectionPoints = "inspection.points",
    InspectionSpan = "inspection.span",
    InspectionSizeX = "inspection.sizeX",
    InspectionSizeY = "inspection.sizeY",
    InspectionPointsPerSide = "inspection.pointsPerSide",
    InspectionDepth = "inspection.depth",
    InspectionApproach = "inspection.approach",
    InspectionOvertravel = "inspection.overtravel",
    InspectionFeed = "inspection.feed",
    InspectionProbeTravel = "inspection.probeTravel",
    InspectionClearance = "inspection.clearance",
    InspectionTolerance = "inspection.tolerance",
    PlacementReference = "placement.reference",
    PlacementX = "placement.x",
    PlacementY = "placement.y",
    PlacementZ = "placement.z",
    PlacementPick = "placement.pick",
}

impl Serialize for ParamKey {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.text())
    }
}

impl<'de> Deserialize<'de> for ParamKey {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::parse(&text).ok_or_else(|| serde::de::Error::custom(format!("{text} is not a parameter key")))
    }
}
