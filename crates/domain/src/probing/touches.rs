//! A run of an inspection's touches sent one by one (`InspectionRun`), each a probe touch of its
//! own, so the machine reports every contact even where a played file's would report nothing:
//!
//! - the touch on the top goes straight down from where the probe is, fast, then slowly from the
//!   back-off above its fast contact; its slow contact is the Z the side touches are below (a
//!   pocket touches no top: its sides are at the height the probe starts);
//! - each side touch is reached by a move up to the clearance height, over its start and down to
//!   it (`MoveTo`), from the travel height above the top at its approach feed (in a pocket, which
//!   touches no top, its fast touch goes straight across to its start instead), then touches
//!   fast, and slowly from the back-off before its fast contact; its slow contact counts;
//! - a move up to the clearance height ends it.
//!
//! `TouchRun` says which command goes next and keeps what each answer found; sending them, and
//! stopping, is the app's.

use openspindle_machine_contract::commands::{MachineCommand, MoveApproach, ProbeContact};

use super::tasks::inspection::plan::{InspectionRun, InspectionTouch};

/// How far past its back-off a slow touch searches, mm: the surface its fast touch found lies
/// within the back-off, and this much more is spare.
const SLOW_OVERTRAVEL: f64 = 1.0;

/// Where a run is: the step to send next, or the one whose command is out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TouchStep {
    /// The touch on the top where the probe starts (it needs no move there).
    Top(TouchPhase),
    /// A side touch, by its index.
    Side(usize, TouchPhase),
    /// Up to the clearance height where the last touch ended.
    Retract,
    /// Every step answered: the contacts are measured.
    Done,
}

/// A touch's part: the move up and over to its start, then the fast and the slow touch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TouchPhase {
    Approach,
    Fast,
    Slow,
}

/// An inspection's touches under way, from where the probe was when the run started.
#[derive(Clone, Debug, PartialEq)]
pub struct TouchRun {
    touches: InspectionRun,
    /// Where the probe was when the run started, machine coordinates.
    start: [f64; 3],
    step: TouchStep,
    /// The machine Z of the top's contact, which the side touches are below.
    top: Option<f64>,
    /// The touch's fast contact, which its slow touch starts from.
    fast: Option<[f64; 3]>,
    /// The slow contact of each side touch so far, machine coordinates.
    contacts: Vec<[f64; 3]>,
}

impl TouchRun {
    /// The run of `touches` from `start`, where the probe is (machine coordinates).
    pub fn new(touches: InspectionRun, start: [f64; 3]) -> Self {
        let step = match touches.top {
            Some(_) => TouchStep::Top(TouchPhase::Fast),
            None => first_side(&touches),
        };
        Self { touches, start, step, top: None, fast: None, contacts: Vec::new() }
    }

    /// The slow contact of each side touch so far, machine coordinates.
    pub fn contacts(&self) -> &[[f64; 3]] {
        &self.contacts
    }

    /// The command of the step to send next, the machine at `at` (its position, which the move up
    /// at the end starts from); None once every step is answered.
    pub fn next(&self, at: Option<[f64; 3]>) -> Result<Option<MachineCommand>, String> {
        let (from_start, phase, touch) = match self.step {
            TouchStep::Done => return Ok(None),
            TouchStep::Retract => {
                let [x, y, _] = at.ok_or("The machine has not reported its position.")?;
                return Ok(Some(MachineCommand::MoveTo { x, y, z: None, approach: None }));
            }
            TouchStep::Top(phase) => {
                (self.start, phase, self.touches.top.as_ref().ok_or("The run has no touch on the top.")?)
            }
            TouchStep::Side(index, phase) => {
                let touch = self.touches.sides.get(index).ok_or("The run has no such touch.")?;
                (self.side_start(touch), phase, touch)
            }
        };
        Ok(Some(match phase {
            // Up, over, and from the travel height above the top down at the touch's approach feed.
            TouchPhase::Approach => {
                let [x, y, z] = from_start;
                let approach = self
                    .top
                    .map(|top| MoveApproach {
                        distance: (top + self.touches.travel_z - z).max(0.0),
                        feed: touch.approach_feed,
                    })
                    .filter(|approach| approach.distance > 0.0 && approach.feed > 0.0);
                MachineCommand::MoveTo { x, y, z: Some(z), approach }
            }
            TouchPhase::Fast => MachineCommand::ProbeTouch {
                from: from_start,
                to: along(from_start, touch.direction, touch.distance),
                feed: touch.fast_feed,
            },
            TouchPhase::Slow => {
                let fast = self.fast.ok_or("The fast touch has no contact.")?;
                let from = along(fast, touch.direction, -touch.back_off);
                MachineCommand::ProbeTouch {
                    from,
                    to: along(from, touch.direction, touch.back_off + SLOW_OVERTRAVEL),
                    feed: touch.slow_feed,
                }
            }
        }))
    }

    /// The step's answer (`contact` for a touch): what it found kept, then the next step. Err when
    /// a touch found nothing.
    pub fn answered(&mut self, contact: Option<ProbeContact>) -> Result<(), String> {
        let sides = self.touches.sides.len();
        let number = |step: TouchStep| match step {
            TouchStep::Top(_) => "The touch on the top".to_owned(),
            TouchStep::Side(index, _) => format!("Touch {} of {sides}", index + 1),
            TouchStep::Retract | TouchStep::Done => "The move up".to_owned(),
        };
        let touched = |contact: Option<ProbeContact>, step: TouchStep, distance: f64| match contact {
            Some(ProbeContact { machine, touched: true }) => Ok(machine),
            Some(_) => Err(format!("{} found nothing within {} mm.", number(step), millimetres(distance))),
            None => Err(format!("{} reported no contact.", number(step))),
        };
        let step = self.step;
        let touch = self.step_touch();
        let distance = touch.map_or(0.0, |touch| touch.distance);
        let slow = touch.map_or(0.0, |touch| touch.back_off + SLOW_OVERTRAVEL);
        self.step = match step {
            TouchStep::Top(TouchPhase::Approach) => TouchStep::Top(TouchPhase::Fast),
            TouchStep::Top(TouchPhase::Fast) => {
                self.fast = Some(touched(contact, step, distance)?);
                TouchStep::Top(TouchPhase::Slow)
            }
            TouchStep::Top(TouchPhase::Slow) => {
                let [_, _, z] = touched(contact, step, slow)?;
                self.top = Some(z);
                self.fast = None;
                first_side(&self.touches)
            }
            TouchStep::Side(index, TouchPhase::Approach) => TouchStep::Side(index, TouchPhase::Fast),
            TouchStep::Side(index, TouchPhase::Fast) => {
                self.fast = Some(touched(contact, step, distance)?);
                TouchStep::Side(index, TouchPhase::Slow)
            }
            TouchStep::Side(index, TouchPhase::Slow) => {
                self.contacts.push(touched(contact, step, slow)?);
                self.fast = None;
                match index + 1 < sides {
                    true => side_begins(&self.touches, index + 1),
                    false => TouchStep::Retract,
                }
            }
            TouchStep::Retract | TouchStep::Done => TouchStep::Done,
        };
        Ok(())
    }

    /// The step's touch.
    fn step_touch(&self) -> Option<&InspectionTouch> {
        match self.step {
            TouchStep::Top(_) => self.touches.top.as_ref(),
            TouchStep::Side(index, _) => self.touches.sides.get(index),
            TouchStep::Retract | TouchStep::Done => None,
        }
    }

    /// Where a side touch starts on the machine: its X and Y from where the run started, its Z
    /// from the top's contact (from where it started, without one).
    fn side_start(&self, touch: &InspectionTouch) -> [f64; 3] {
        let [x, y, z] = self.start;
        let base = self.top.unwrap_or(z);
        [x + touch.start[0], y + touch.start[1], base + touch.start[2]]
    }
}

/// The first side touch, or the move up when there is none.
fn first_side(touches: &InspectionRun) -> TouchStep {
    match touches.sides.is_empty() {
        true => TouchStep::Retract,
        false => side_begins(touches, 0),
    }
}

/// Where side touch `index` begins: after a top, with the move up, over and down to its start;
/// in a pocket, which touches no top, with its fast touch, whose probe touch goes straight
/// across to its start at the height the run started (as the program's would).
fn side_begins(touches: &InspectionRun, index: usize) -> TouchStep {
    match touches.top {
        Some(_) => TouchStep::Side(index, TouchPhase::Approach),
        None => TouchStep::Side(index, TouchPhase::Fast),
    }
}

/// `at` moved `distance` along `direction`.
fn along(at: [f64; 3], direction: [f64; 3], distance: f64) -> [f64; 3] {
    [0, 1, 2].map(|axis| at[axis] + direction[axis] * distance)
}

/// A length in mm as a message says it: to the nanometre, without trailing zeros.
fn millimetres(value: f64) -> String {
    let rounded = (value * 1e6).round() / 1e6;
    match rounded == 0.0 {
        true => "0".to_owned(),
        false => format!("{rounded}"),
    }
}
