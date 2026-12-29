//! Probing operations as a strategy and a probe tool: the user picks what the
//! operation is to do, its strategy (an outside corner, a touch-off, a height map…), then one of
//! the library's probes that can do it on the setup's machine, then its settings. A method
//! performs strategies: either OpenSpindle's own NC, made of the machine's probing NC
//! (`MachineProbing::nc`), or a cycle of the machine's firmware (`MachineProbing::cycles`). A
//! machine supports a strategy where it has a method for it; which method runs is the
//! machine's to decide, not the user's.
//!
//! `ProbingMethod<P, S>` is a struct
//! of fn pointers; `TaskMethod`, a method of any one task, is an enum of the four, its variant
//! the method's task.

use serde::{Deserialize, Serialize};

use crate::compile::toolpath_bounds::SetupMachining;
use crate::diagnostics::Issue;
use crate::setup::setup::Setup;
use crate::tools::tool::{ProbeProfile, Tool};
use openspindle_nc::gcode::GCodeProgram;

use super::generic::specs::PartialGenericSpecs;
use super::parameters::ParameterSpecs;
use super::placement::AnchorStart;
use super::preview::{ProbeGrid, ProbeTouch};
use super::probe::{ProbeProgram, ProbingSections};
use super::tasks::grid::params::{GridParams, GridSpecs};
use super::tasks::inspection::fit::ContactsReader;
use super::tasks::inspection::params::{InspectionParams, InspectionSpecs};
use super::tasks::origin::params::{OriginParams, OriginSpecs};
use super::tasks::outline::params::{OutlineParams, OutlineSpecs};
use super::tasks::single_surface::params::{SingleSurfaceParams, SingleSurfaceSpecs};

/// What a probing operation does, which decides its parameters: probe a height grid, touch off a
/// surface and set work Z there, trace an outline, or find a work origin.
pub use crate::operations::operation::ProbingTask;

/// The ranges and defaults a method gives a task's numeric parameters, of whichever task.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum TaskSpecs {
    Grid(GridSpecs),
    SingleSurface(SingleSurfaceSpecs),
    Outline(OutlineSpecs),
    Origin(OriginSpecs),
    /// Boxed: its specs are the largest by far.
    Inspection(Box<InspectionSpecs>),
}

/// Which of a task's numeric parameters a method reads, of whichever task.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum TaskReads {
    Grid(<GridSpecs as ParameterSpecs>::Reads),
    SingleSurface(<SingleSurfaceSpecs as ParameterSpecs>::Reads),
    Outline(<OutlineSpecs as ParameterSpecs>::Reads),
    Origin(<OriginSpecs as ParameterSpecs>::Reads),
    Inspection(<InspectionSpecs as ParameterSpecs>::Reads),
}

/// What the user wants a probing operation to do, whoever performs it: find a corner or a centre
/// and set the work origin there, touch off the stock top, probe a height map, trace an outline,
/// inspect an edge or a rectangle. A user intent with a generic name; the setup's machine's
/// methods decide whether and how it runs. Its task decides the operation's parameters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum StrategyId {
    OutsideCorner,
    InsideCorner,
    PocketCenter,
    BossCenter,
    SingleSurface,
    HeightMap,
    OutlineTrace,
    Straightness,
    RectangularFeature,
}

impl StrategyId {
    /// Every strategy a probing operation can have, in the order they are offered.
    pub const ALL: [Self; 9] = [
        Self::OutsideCorner,
        Self::InsideCorner,
        Self::PocketCenter,
        Self::BossCenter,
        Self::SingleSurface,
        Self::HeightMap,
        Self::OutlineTrace,
        Self::Straightness,
        Self::RectangularFeature,
    ];

    /// The id as operations store it and asset keys name it.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::OutsideCorner => "outside-corner",
            Self::InsideCorner => "inside-corner",
            Self::PocketCenter => "pocket-center",
            Self::BossCenter => "boss-center",
            Self::SingleSurface => "single-surface",
            Self::HeightMap => "height-map",
            Self::OutlineTrace => "outline-trace",
            Self::Straightness => "straightness",
            Self::RectangularFeature => "rectangular-feature",
        }
    }

    /// A stored or chosen id as a strategy OpenSpindle knows; None for any other.
    pub fn parse(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|strategy| strategy.as_str() == id)
    }

    /// What it does, which decides an operation's parameters.
    pub const fn task(self) -> ProbingTask {
        match self {
            Self::OutsideCorner | Self::InsideCorner | Self::PocketCenter | Self::BossCenter => {
                ProbingTask::Origin
            }
            Self::SingleSurface => ProbingTask::SingleSurface,
            Self::HeightMap => ProbingTask::Grid,
            Self::OutlineTrace => ProbingTask::Outline,
            Self::Straightness | Self::RectangularFeature => ProbingTask::Inspection,
        }
    }

    /// What it is shown as, and what a new operation of it is named.
    pub const fn label(self) -> &'static str {
        match self {
            Self::OutsideCorner => "Outside Corner",
            Self::InsideCorner => "Inside Corner",
            Self::PocketCenter => "Pocket Center",
            Self::BossCenter => "Boss Center",
            Self::SingleSurface => "Z Surface",
            Self::HeightMap => "Height Map",
            Self::OutlineTrace => "Outline Trace",
            Self::Straightness => "Straightness",
            Self::RectangularFeature => "Rectangular Feature",
        }
    }

    pub const fn description(self) -> &'static str {
        match self {
            Self::OutsideCorner => "Find an outside corner of the stock and set the work origin there.",
            Self::InsideCorner => "Find an inside corner and set the work origin there.",
            Self::PocketCenter => "Find the center of a pocket or bore and set work X and Y there.",
            Self::BossCenter => {
                "Find the center of a boss, such as the stock itself, and set the work origin there."
            }
            Self::SingleSurface => "Probe the stock's top surface and set work Z there.",
            Self::HeightMap => {
                "Probe a height grid on the stock surface; the machine compensates later cuts for it."
            }
            Self::OutlineTrace => "Trace the edges of the setup's work area before cutting.",
            Self::Straightness => "Touch points along an edge and measure its straightness and angle.",
            Self::RectangularFeature => {
                "Touch the sides of a boss or pocket and measure its size, center and squareness."
            }
        }
    }
}

/// The probe an operation selects: the T number its NC selects and the library probe bound there.
#[derive(Debug, Clone, PartialEq)]
pub struct BoundProbe {
    pub number: i64,
    pub tool: Tool,
    pub profile: ProbeProfile,
}

/// A method's NC for a planned operation, or why there is none.
pub type Generation = Result<ProbeProgram, Vec<Issue>>;

/// Issues of one family of codes as any issues, as a generation's failure holds them.
pub fn any_issues<C: Into<String>>(issues: Vec<Issue<C>>) -> Vec<Issue> {
    issues
        .into_iter()
        .map(|issue| Issue {
            severity: issue.severity,
            code: issue.code.into(),
            message: issue.message,
            places: issue.places,
        })
        .collect()
}

/// What a method writes its NC from, but its parameters.
#[derive(Clone, Copy)]
pub struct StrategyContext<'a> {
    pub setup: &'a Setup,
    pub probe: &'a BoundProbe,
    pub machine: &'a MachineProbing,
    /// Where the setup's other operations cut, measured only if the method reads it.
    pub machining: &'a SetupMachining<'a>,
}

/// What a method writes its NC from.
pub struct StrategyInput<'a, P> {
    pub params: &'a P,
    pub setup: &'a Setup,
    pub probe: &'a BoundProbe,
    pub machine: &'a MachineProbing,
    /// Where the setup's other operations cut, measured only if the method reads it.
    pub machining: &'a SetupMachining<'a>,
}

// Borrows only, whatever the parameters are.
impl<P> Clone for StrategyInput<'_, P> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<P> Copy for StrategyInput<'_, P> {}

impl<'a> StrategyContext<'a> {
    /// The input with an operation's parameters.
    pub fn with<P>(self, params: &'a P) -> StrategyInput<'a, P> {
        StrategyInput {
            params,
            setup: self.setup,
            probe: self.probe,
            machine: self.machine,
            machining: self.machining,
        }
    }
}

/// Why a method cannot probe with a probe tool it accepts, in a table entry
/// (`ProbingMethod::refuses`).
pub type Refuses = fn(&Tool, Option<i64>) -> Option<String>;

/// Why a method cannot run on a setup, with an operation's parameters where given
/// (`ProbingMethod::blocked`).
pub type Blocked<P> = fn(&Setup, &MachineProbing, Option<&P>) -> Option<String>;

/// A way to perform strategies of one task: OpenSpindle's own NC, or a cycle of a machine's
/// firmware. It says which machines run it, which probes it probes with, the ranges and defaults
/// of the task's parameters with it, and its NC.
pub struct ProbingMethod<P, S: ParameterSpecs> {
    /// Internal, never stored: generic methods' ids are plain, a machine's are prefixed.
    pub id: &'static str,
    /// The strategies it performs, of its task.
    pub strategies: &'static [StrategyId],
    pub description: &'static str,
    /// Whether a machine runs it, whatever the probe: a generic method needs the machine's ranges
    /// for it and the NC it is made of. None for a machine's own cycles, which it runs.
    pub runs_on: Option<fn(&MachineProbing) -> bool>,
    /// Whether it can probe with a probe of this profile: what the probe must sense or carry for
    /// it. Whether the machine's firmware lets that probe do the task is the machine's to say
    /// (`MachineProbing::probes`).
    pub accepts: fn(&ProbeProfile, &MachineProbing) -> bool,
    /// Why it cannot probe with a probe tool it accepts, such as a ball it does not take, naming
    /// the tool and `number`, the setup's table entry that holds it; None where it can.
    /// Assigning another tool there, or correcting this one in the tool library, fixes it.
    pub refuses: Option<Refuses>,
    /// Why it cannot run on this setup, with an operation's parameters where given and otherwise
    /// whatever they are; None where it can. Another method of the strategy runs instead where
    /// there is one (`method_for`); generating its NC still fails on its own where it cannot.
    pub blocked: Option<Blocked<P>>,
    /// The task's parameters with it on the machine: their ranges and defaults.
    pub parameters: fn(&MachineProbing) -> S,
    /// Which of those parameters it reads with an operation's parameters, so that its form leaves
    /// out the others; None, it reads them all.
    pub reads: Option<fn(&P) -> S::Reads>,
    /// A new operation's parameters for a strategy, fitted to the setup and where it cuts.
    pub defaults: fn(&Setup, &S, &SetupMachining<'_>, StrategyId) -> P,
    pub generate: fn(&StrategyInput<'_, P>) -> Generation,
    /// Why it writes the machine's work offset whatever the operation's Override WCS says, for
    /// these parameters: a cycle of the machine's own that always sets it and cannot only
    /// measure. None where it writes the work offset only as Override WCS asks, or never.
    pub forces_work_offset: Option<fn(&P) -> String>,
}

/// A method of one task, with that task's parameters and specs: what registries hold. Its
/// variant tells which.
pub enum TaskMethod {
    Grid(ProbingMethod<GridParams, GridSpecs>),
    SingleSurface(ProbingMethod<SingleSurfaceParams, SingleSurfaceSpecs>),
    Outline(ProbingMethod<OutlineParams, OutlineSpecs>),
    Origin(ProbingMethod<OriginParams, OriginSpecs>),
    Inspection(InspectionMethod),
}

/// An inspection's method, and which of the contacts its run reports are its side touches.
pub struct InspectionMethod {
    pub method: ProbingMethod<InspectionParams, InspectionSpecs>,
    pub contacts: ContactsReader,
}

/// The same expression over each variant's method.
macro_rules! each_method {
    ($method:expr, $bound:ident => $body:expr) => {
        match $method {
            TaskMethod::Grid($bound) => $body,
            TaskMethod::SingleSurface($bound) => $body,
            TaskMethod::Outline($bound) => $body,
            TaskMethod::Origin($bound) => $body,
            TaskMethod::Inspection(InspectionMethod { method: $bound, .. }) => $body,
        }
    };
}

impl TaskMethod {
    pub fn task(&self) -> ProbingTask {
        match self {
            Self::Grid(_) => ProbingTask::Grid,
            Self::SingleSurface(_) => ProbingTask::SingleSurface,
            Self::Outline(_) => ProbingTask::Outline,
            Self::Origin(_) => ProbingTask::Origin,
            Self::Inspection(_) => ProbingTask::Inspection,
        }
    }

    pub fn id(&self) -> &'static str {
        each_method!(self, method => method.id)
    }

    pub fn strategies(&self) -> &'static [StrategyId] {
        each_method!(self, method => method.strategies)
    }

    pub fn description(&self) -> &'static str {
        each_method!(self, method => method.description)
    }

    /// Whether a machine runs it (`ProbingMethod::runs_on`): true without a say.
    pub fn runs_on(&self, machine: &MachineProbing) -> bool {
        each_method!(self, method => method.runs_on.is_none_or(|runs_on| runs_on(machine)))
    }

    /// Whether it can probe with a probe of this profile (`ProbingMethod::accepts`).
    pub fn accepts(&self, profile: &ProbeProfile, machine: &MachineProbing) -> bool {
        each_method!(self, method => (method.accepts)(profile, machine))
    }

    /// Why it cannot probe with a probe tool it accepts (`ProbingMethod::refuses`); None where it
    /// can.
    pub fn refuses(&self, tool: &Tool, number: Option<i64>) -> Option<String> {
        each_method!(self, method => method.refuses.and_then(|refuses| refuses(tool, number)))
    }

    /// Why it cannot run on this setup whatever an operation's parameters
    /// (`ProbingMethod::blocked`); None where it can.
    pub fn blocked(&self, plate: &Setup, machine: &MachineProbing) -> Option<String> {
        each_method!(self, method => method.blocked.and_then(|blocked| blocked(plate, machine, None)))
    }

    /// The task's parameters with it on the machine.
    pub fn parameters(&self, machine: &MachineProbing) -> TaskSpecs {
        match self {
            Self::Grid(method) => TaskSpecs::Grid((method.parameters)(machine)),
            Self::SingleSurface(method) => TaskSpecs::SingleSurface((method.parameters)(machine)),
            Self::Outline(method) => TaskSpecs::Outline((method.parameters)(machine)),
            Self::Origin(method) => TaskSpecs::Origin((method.parameters)(machine)),
            Self::Inspection(inspection) => {
                TaskSpecs::Inspection(Box::new((inspection.method.parameters)(machine)))
            }
        }
    }
}

/// The NC a machine's probe switches its pointer on with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProbePointer {
    pub on: &'static [&'static str],
}

/// The NC that shows that the probe is about to touch, and that it has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProbeIndicator {
    pub touching: &'static [&'static str],
    pub touched: &'static [&'static str],
}

/// A touch-off's fast and slow feeds (mm/min) and the back-off between them (mm), and the feed
/// a probe comes down to a side touch's depth at, where the machine sets one (else the
/// inspection's own feed).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TouchMotion {
    pub fast_feed: f64,
    pub slow_feed: f64,
    pub back_off: f64,
    pub approach_feed: Option<f64>,
}

/// The machine's NC that generic methods are made of: readying a probe, its pointer and
/// indicator, travel to an anchored start, and the touch motion its firmware configures.
#[derive(Debug, Clone, Copy)]
pub struct ProbingNc {
    /// Before a probe probes: the spindle stopped, millimetres and absolute distances, its tool
    /// change.
    pub select: fn(&BoundProbe) -> Vec<String>,
    /// Switches the probe's pointer on; None for a machine that has none to switch.
    pub pointer: Option<ProbePointer>,
    /// Shows that the probe is about to touch, and that it has; empty where nothing shows it.
    pub indicator: ProbeIndicator,
    /// Travel to an anchored start in machine coordinates, at the height the probe travels at.
    pub travel: fn(&AnchorStart) -> Vec<String>,
    /// A touch-off's fast and slow feeds and the back-off between them.
    pub touch: TouchMotion,
    /// Whether the firmware reports the contact of each G38.2 touch in a played file, which an
    /// inspection's result is read from: without it, inspection runs only interactively.
    pub reports_contacts: bool,
}

/// Where any NC file probes, as the machine's firmware reads it: previews.
#[derive(Debug, Clone, Copy)]
pub struct ProbingReaders {
    /// Its grids, in the probe's or the machine's frame.
    pub grids: fn(&GCodeProgram) -> Vec<ProbeGrid>,
    /// Its touch-offs, after the grids they follow.
    pub touches: fn(&GCodeProgram, &[ProbeGrid]) -> Vec<ProbeTouch>,
}

/// How a machine probes: which probes its firmware lets do which task and in which T number, the
/// NC generic methods are made of, the ranges they take on it, its firmware's own cycles, and how
/// its NC reads as probing in any file.
pub struct MachineProbing {
    /// Whether its firmware lets a probe with this profile do the task, whatever the method.
    pub probes: fn(ProbingTask, &ProbeProfile) -> bool,
    /// The T number the firmware needs a probe with this profile in; None where any number goes.
    pub slot: fn(&ProbeProfile) -> Option<i64>,
    pub nc: ProbingNc,
    /// The machine's ranges and defaults for the generic methods it runs, by method id.
    pub specs: PartialGenericSpecs,
    /// Its firmware's own cycles, preferred to the generic methods for the strategies they perform.
    pub cycles: Vec<TaskMethod>,
    /// How its NC reads as probing in a program's sections.
    pub sections: ProbingSections,
    /// Where any NC file probes, as the machine's firmware reads it: previews.
    pub readers: ProbingReaders,
}

impl MachineProbing {
    /// Whether its firmware lets a probe with this profile do the task (`probes`).
    pub fn probes(&self, task: ProbingTask, profile: &ProbeProfile) -> bool {
        (self.probes)(task, profile)
    }

    /// The T number the firmware needs a probe with this profile in (`slot`).
    pub fn slot(&self, profile: &ProbeProfile) -> Option<i64> {
        (self.slot)(profile)
    }
}
