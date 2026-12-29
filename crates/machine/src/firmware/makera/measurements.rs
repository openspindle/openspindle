//! What the Z1 measures during a job, read from the lines its own routines
//! report.

use openspindle_machine_contract::height_map::{HEIGHT_MAP_AXIS_SAMPLES, HEIGHT_MAP_SAMPLES};
use openspindle_machine_contract::job::{GridStatus, JobMeasurement, MAX_ROUTINE_CONTACTS, TouchTarget};
use openspindle_machine_contract::primitives::is_coordinate;
use openspindle_machine_contract::telemetry::Telemetry;
use openspindle_nc::numbers::{fixed, round_half_up};

use super::height_map::{is_divider, number_length, parse_makera_height_map};

const MAX_MEASUREMENTS: usize = 100;

/// The routine states whose contacts are measurements: the tool sensor, the stock.
const CALIBRATING: u8 = 3;
const Z_PROBING: u8 = 5;

/// A reported line read against a fixed format, from its start.
struct Cursor<'a>(&'a str);

impl<'a> Cursor<'a> {
    fn literal(&mut self, text: &str) -> Option<()> {
        self.0 = self.0.strip_prefix(text)?;
        Some(())
    }

    fn take(&mut self, length: usize) -> Option<&'a str> {
        if length == 0 {
            return None;
        }
        let (taken, rest) = self.0.split_at_checked(length)?;
        self.0 = rest;
        Some(taken)
    }

    /// `[+-]?(?:\d+(?:\.\d*)?|\.\d+)`
    fn number(&mut self) -> Option<&'a str> {
        self.take(number_length(self.0.as_bytes()))
    }

    /// `\d+`
    fn digits(&mut self) -> Option<&'a str> {
        self.take(self.0.bytes().take_while(u8::is_ascii_digit).count())
    }

    fn end(&self) -> Option<()> {
        self.0.is_empty().then_some(())
    }
}

/// Whitespace as the measurement lines' `\s` takes it: tab to carriage return, space, no-break
/// space, Unicode's space separators, the line and paragraph separators and the byte order mark.
fn is_line_space(character: char) -> bool {
    matches!(
        u32::from(character),
        0x09..=0x0d | 0x20 | 0xa0 | 0x1680 | 0x2000..=0x200a | 0x2028 | 0x2029 | 0x202f | 0x205f | 0x3000 | 0xfeff
    )
}

/// Whether `text` starts with `word` in any case, followed by no further word character.
fn starts_with_word(text: &str, word: &str) -> bool {
    text.get(..word.len()).is_some_and(|head| head.eq_ignore_ascii_case(word))
        && !text.as_bytes().get(word.len()).is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
}

/// ATCHandler echoes each script line; M497.n sets the state its routine is in.
fn routine_state(text: &str) -> Option<u8> {
    match text.strip_prefix("M497.")?.as_bytes() {
        [digit] if digit.is_ascii_digit() => Some(digit - b'0'),
        _ => None,
    }
}

/// `[PRB:x,y,z:1]`: a contact, in machine coordinates.
fn contact(text: &str) -> Option<[&str; 3]> {
    let mut line = Cursor(text);
    line.literal("[PRB:")?;
    let x = line.number()?;
    line.literal(",")?;
    let y = line.number()?;
    line.literal(",")?;
    let z = line.number()?;
    line.literal(":1]")?;
    line.end()?;
    Some([x, y, z])
}

/// A routine's echoed search across X or Y: its sides, where the Z probe only goes down.
fn side_search(text: &str) -> bool {
    text.get(..5).is_some_and(|head| head.eq_ignore_ascii_case("G38.2"))
        && text.get(5..).is_some_and(|rest| {
            matches!(rest.trim_start_matches(is_line_space).chars().next(), Some('X' | 'Y' | 'x' | 'y'))
        })
}

/// The start of CartGridStrategy's rectangular probe: its start, its size and its points.
struct GridStart<'a> {
    x: &'a str,
    y: &'a str,
    width: &'a str,
    depth: &'a str,
    columns: &'a str,
    rows: &'a str,
}

fn grid_start(text: &str) -> Option<GridStart<'_>> {
    let mut line = Cursor(text);
    line.literal("Probe start ht: ")?;
    line.number()?;
    line.literal(" mm, start MCS x,y: ")?;
    let x = line.number()?;
    line.literal(",")?;
    let y = line.number()?;
    line.literal(", rectangular bed width,height in mm: ")?;
    let width = line.number()?;
    line.literal(",")?;
    let depth = line.number()?;
    line.literal(", grid size: ")?;
    let columns = line.digits()?;
    line.literal("x")?;
    let rows = line.digits()?;
    line.end()?;
    Some(GridStart { x, y, width, depth, columns, rows })
}

/// `DEBUG: Xx, Yy, Zz`: a probed point.
fn grid_point(text: &str) -> Option<[&str; 3]> {
    let mut line = Cursor(text);
    line.literal("DEBUG: X")?;
    let x = line.number()?;
    line.literal(", Y")?;
    let y = line.number()?;
    line.literal(", Z")?;
    let z = line.number()?;
    line.end()?;
    Some([x, y, z])
}

/// A row of print_bed_level's table: its Y, then `|`.
fn table_row(text: &str) -> bool {
    let mut line = Cursor(text);
    line.number().is_some() && line.0.starts_with('|')
}

fn range(text: &str) -> Option<&str> {
    let mut line = Cursor(text);
    line.literal("Max deviation between highest and lowest: ")?;
    let range = line.number()?;
    line.end()?;
    Some(range)
}

fn grid_failed(text: &str) -> bool {
    starts_with_word(text, "probe failed to complete") || starts_with_word(text, "finding bed failed")
}

/// A reported number as a job carries it (`JobMeasurement`), None when it is not finite or
/// beyond ±10 m: one such value would make every snapshot of the job invalid.
fn reported(text: &str) -> Option<f64> {
    text.parse().ok().filter(|value| is_coordinate(*value))
}

fn axis(size: f64, count: u32) -> Vec<f64> {
    (0..count)
        .map(|index| {
            let value = size * f64::from(index) / f64::from(count - 1);
            // JSON has no negative zero.
            fixed(value, 4).parse().unwrap_or(value) + 0.0
        })
        .collect()
}

fn job_line(telemetry: Option<&Telemetry>) -> Option<u64> {
    telemetry.and_then(|telemetry| telemetry.job).map(|job| job.line)
}

/// Where and when a routine's first contact came.
#[derive(Debug, Clone, Copy)]
struct Started {
    line: Option<u64>,
    at: f64,
}

/// The grid being probed: where it is in the list, and where its points are.
#[derive(Debug, Clone, Copy)]
struct ProbingGrid {
    index: usize,
    start: [f64; 2],
    width: f64,
    depth: f64,
    columns: u32,
    rows: u32,
}

/// What the Z1 reports while its own routines run (ATCHandler's scripts reply to every
/// connection, even from a played file): the tool sensor's and the Z probe's contacts
/// ([PRB:x,y,z:1], the slow touch last), the 3D probing routines' contacts (M480), and
/// CartGridStrategy's rectangular probe, point by point (DEBUG: X Y Z) and then as the height map
/// it prints. Lines from a played file itself go to the firmware's null stream, so a G32 or G38.2
/// written in the program reports nothing.
///
/// The corner routines outside a pocket queue their lines, echoed after M497.5 like the Z probe's,
/// and search across X and Y after touching the top; the others run theirs at once, unechoed, so
/// their contacts come without a routine state. Either way a routine's contacts, until Done ATC,
/// are one measurement.
#[derive(Debug, Default)]
pub struct MakeraMeasurements {
    state: Option<u8>,
    /// The measurement the next contact refines: a tool's fast touch, or a routine's contacts.
    touch_index: Option<usize>,
    /// The contacts of the routine running. A Z probe's are held until it ends, as a corner
    /// routine touches the top the same way before its sides.
    contacts: Vec<[f64; 3]>,
    /// The last contact's work X and Y, from the work origin reported with it.
    last_work: Option<[f64; 2]>,
    /// Whether the routine running has searched across X or Y.
    sides: bool,
    started: Option<Started>,
    table: Option<Vec<String>>,
    /// The table holds its divider: the next line, its X axis, completes it.
    divided: bool,
    items: Vec<JobMeasurement>,
}

impl MakeraMeasurements {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn list(&self) -> &[JobMeasurement] {
        &self.items
    }

    /// Reads one reported line; true when the measurements changed.
    pub fn read(&mut self, text: &str, telemetry: Option<&Telemetry>, now: f64) -> bool {
        if let Some(state) = routine_state(text) {
            let changed = self.end_routine();
            self.state = Some(state);
            return changed;
        }
        if starts_with_word(text, "done atc") {
            let changed = self.end_routine();
            self.state = None;
            return changed;
        }
        if side_search(text) {
            self.sides = true;
            return false;
        }
        if let Some(contact) = contact(text) {
            return self.touch(contact, telemetry, now);
        }
        let grid = self.probing_grid();
        if let Some(start) = grid_start(text) {
            return self.start_grid(&start, job_line(telemetry), now);
        }
        let Some(grid) = grid else { return false };
        if let Some(point) = grid_point(text) {
            return self.point(grid, point);
        }
        if self.table.is_some() || table_row(text) {
            return self.table_line(grid, text);
        }
        if let Some(range) = range(text) {
            return reported(range).is_some_and(|spread| {
                self.patch(grid, |measurement| {
                    if let JobMeasurement::Grid { range, .. } = measurement {
                        *range = Some(spread);
                    }
                })
            });
        }
        let status = if text.eq_ignore_ascii_case("probe completed")
            || text.eq_ignore_ascii_case("probe completed.")
        {
            GridStatus::Completed
        } else if grid_failed(text) {
            GridStatus::Failed
        } else {
            return false;
        };
        self.patch(grid, |measurement| {
            if let JobMeasurement::Grid { status: current, .. } = measurement {
                *current = status;
            }
        })
    }

    /// The end of a routine: a Z probe that searched no side touched the stock top where its last
    /// (slow) contact was. True when that added a measurement.
    fn end_routine(&mut self) -> bool {
        let surface = match (self.contacts.last().copied(), self.started) {
            (Some(last), Some(started)) if self.state == Some(Z_PROBING) && !self.sides => {
                self.add(JobMeasurement::Touch {
                    target: TouchTarget::Surface,
                    tool: None,
                    machine: last,
                    work: self.last_work,
                    line: started.line,
                    at: started.at,
                })
            }
            _ => false,
        };
        self.touch_index = None;
        self.contacts.clear();
        self.last_work = None;
        self.sides = false;
        self.started = None;
        surface
    }

    fn touch(&mut self, [x, y, z]: [&str; 3], telemetry: Option<&Telemetry>, now: f64) -> bool {
        let (Some(machine_x), Some(machine_y), Some(machine_z)) = (reported(x), reported(y), reported(z))
        else {
            return false;
        };
        let contact = [machine_x, machine_y, machine_z];
        let line = job_line(telemetry);
        if self.state == Some(CALIBRATING) {
            return self.sensor_touch(contact, telemetry, now);
        }
        if self.state.is_some_and(|state| state != Z_PROBING) {
            return false;
        }
        if self.contacts.len() >= MAX_ROUTINE_CONTACTS {
            return false;
        }
        let started = *self.started.get_or_insert(Started { line, at: now });
        self.contacts.push(contact);
        self.last_work = telemetry
            .and_then(|telemetry| telemetry.work_origin.as_ref())
            .map(|origin| [machine_x - origin.x, machine_y - origin.y]);
        // A Z probe's contacts wait for its end; a 3D probing routine's show as they come.
        if self.state == Some(Z_PROBING) && !self.sides {
            return false;
        }
        // The job names it after its operation (`JobExecution`).
        self.refine(JobMeasurement::Contacts {
            contacts: self.contacts.clone(),
            operation: None,
            line: started.line,
            at: started.at,
        })
    }

    /// A tool's contact on the tool sensor as it is changed to; the slow touch refines the fast.
    fn sensor_touch(&mut self, contact: [f64; 3], telemetry: Option<&Telemetry>, now: f64) -> bool {
        self.refine(JobMeasurement::Touch {
            target: TouchTarget::ToolSensor,
            tool: telemetry.and_then(|telemetry| telemetry.requested_tool).map(|tool| tool as i64),
            machine: contact,
            work: None,
            line: job_line(telemetry),
            at: now,
        })
    }

    /// Replaces the measurement the contact refines, or adds it as the one the next refines.
    fn refine(&mut self, measurement: JobMeasurement) -> bool {
        if let Some(index) = self.touch_index {
            if let Some(item) = self.items.get_mut(index) {
                *item = measurement;
            }
            return true;
        }
        if !self.add(measurement) {
            return false;
        }
        self.touch_index = Some(self.items.len() - 1);
        true
    }

    fn start_grid(&mut self, start: &GridStart<'_>, line: Option<u64>, now: f64) -> bool {
        let count = |digits: &str| digits.parse::<f64>().unwrap_or(f64::NAN);
        let (columns, rows) = (count(start.columns), count(start.rows));
        let (Some(start_x), Some(start_y), Some(width), Some(depth)) =
            (reported(start.x), reported(start.y), reported(start.width), reported(start.depth))
        else {
            return false;
        };
        let axis_samples = f64::from(HEIGHT_MAP_AXIS_SAMPLES);
        if columns < 2.0
            || rows < 2.0
            || columns * rows > f64::from(HEIGHT_MAP_SAMPLES)
            || columns > axis_samples
            || rows > axis_samples
        {
            return false;
        }
        let (columns, rows) = (columns as u32, rows as u32);
        self.table = None;
        self.divided = false;
        let mut y_coordinates = axis(depth, rows);
        y_coordinates.reverse();
        self.add(JobMeasurement::Grid {
            start: [start_x, start_y],
            width,
            depth,
            columns,
            rows,
            heights: vec![vec![None; columns as usize]; rows as usize],
            x_coordinates: axis(width, columns),
            y_coordinates,
            range: None,
            status: GridStatus::Probing,
            line,
            at: now,
        })
    }

    /// A probed point, placed by its distance from the grid's first one.
    fn point(&mut self, grid: ProbingGrid, [x, y, z]: [&str; 3]) -> bool {
        let Some(height) = reported(z) else { return false };
        let number = |text: &str| text.parse::<f64>().unwrap_or(f64::NAN);
        let (columns, rows) = (f64::from(grid.columns), f64::from(grid.rows));
        let column = round_half_up((number(x) - grid.start[0]) * (columns - 1.0) / grid.width);
        let from_start = round_half_up((number(y) - grid.start[1]) * (rows - 1.0) / grid.depth);
        let row = rows - 1.0 - from_start;
        if column < 0.0 || column >= columns || row < 0.0 || row >= rows {
            return false;
        }
        self.patch(grid, |measurement| {
            // A grid without width or depth places its first point nowhere; it stays as it was.
            if column.is_nan() || row.is_nan() {
                return;
            }
            if let JobMeasurement::Grid { heights, .. } = measurement
                && let Some(value) =
                    heights.get_mut(row as usize).and_then(|values| values.get_mut(column as usize))
            {
                *value = Some(height);
            }
        })
    }

    /// print_bed_level's rows, divider and X axis; the map replaces the points once complete.
    fn table_line(&mut self, grid: ProbingGrid, text: &str) -> bool {
        let divided = self.divided;
        self.table.get_or_insert_with(Vec::new).push(text.to_owned());
        self.divided |= is_divider(text);
        if !divided {
            return false;
        }
        let mut raw = self.table.take().unwrap_or_default().join("\n");
        self.divided = false;
        raw.push_str("\nok");
        let Ok(map) = parse_makera_height_map(&raw, 0.0, "z1") else { return false };
        if map.columns != grid.columns || map.rows != grid.rows {
            return false;
        }
        self.patch(grid, |measurement| {
            if let JobMeasurement::Grid { heights, x_coordinates, y_coordinates, .. } = measurement {
                *heights = map.heights;
                if let Some(x) = map.x_coordinates {
                    *x_coordinates = x;
                }
                if let Some(y) = map.y_coordinates {
                    *y_coordinates = y;
                }
            }
        })
    }

    fn probing_grid(&self) -> Option<ProbingGrid> {
        match self.items.last()? {
            JobMeasurement::Grid {
                start, width, depth, columns, rows, status: GridStatus::Probing, ..
            } => Some(ProbingGrid {
                index: self.items.len() - 1,
                start: *start,
                width: *width,
                depth: *depth,
                columns: *columns,
                rows: *rows,
            }),
            _ => None,
        }
    }

    /// Changes the grid being probed; false when it is gone.
    fn patch(&mut self, grid: ProbingGrid, change: impl FnOnce(&mut JobMeasurement)) -> bool {
        let Some(measurement) = self.items.get_mut(grid.index) else { return false };
        change(measurement);
        true
    }

    fn add(&mut self, measurement: JobMeasurement) -> bool {
        if self.items.len() >= MAX_MEASUREMENTS {
            return false;
        }
        self.items.push(measurement);
        true
    }
}
