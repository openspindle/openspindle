//! The Z1's firmware (1.1.2), as the preview follows how it moves: its machine
//! coordinates, tool changes, probing routines and park.

use crate::firmware::firmware_model::{FirmwareModel, FirmwareSetup};
use crate::machines::makera_z1::definition::{PROBE_3D_TOOL, PROBE_TOOL};
use crate::machines::makera_z1::motion::Z1_MOTION;
use crate::machines::makera_z1::probe_3d::blocks::{LineRoutine, ORIGIN_ROUTINE, distance_signs, routine_of};
use crate::machines::makera_z1::wired_probe::grid::grid_samples;
use crate::machines::makera_z1::wired_probe::travel::CLEARANCE_Z;
use crate::motion::types::UNKNOWN_TOOL;
use crate::probing::tasks::origin::params::OriginStrategy;
use crate::probing::tasks::origin::plan::origin_start_offset;
use openspindle_nc::gcode::{
    BlockWords, FirmwareBlock, FirmwareEffect, FirmwareMove, FirmwareRates, GCodeFirmware, Point3,
    ToolStatus, Wait,
};
use openspindle_nc::numbers::sign;

/// The Z1's settings as its firmware (1.1.2) moves by them: `src/configZ1.default` and the
/// scripts of ATCHandler.cpp, CartGridStrategy.cpp and ZProbe.cpp. Machine coordinates and
/// distances in millimetres, feeds in mm/min.
mod z1 {
    /// `coordinate.clearance_x` and `_y`: where G28 parks. (`coordinate.clearance_z` is
    /// `CLEARANCE_Z`, as Makera sets it on the Z1 Pro; the default file says -1.)
    pub const CLEARANCE: [f64; 2] = [-11.6, -14.6];
    /// `atc.safe_z_mm`: where calibrating a tool leaves it.
    pub const SAFE_Z: f64 = -20.0;
    /// `coordinate.toolrack_z`: how far calibration and the Z probe search, as G38 distances.
    pub const SEARCH: f64 = -108.0;
    /// A tool on the tool setter touches it within this distance of its centre.
    pub const SETTER_RADIUS: f64 = 5.0;
    /// `atc.probe.*`: the touches of a calibration and of the Z probe.
    pub const TOUCH_FAST: f64 = 500.0;
    pub const TOUCH_SLOW: f64 = 100.0;
    pub const TOUCH_RETRACT: f64 = 1.0;
    /// `zprobe.*` (in mm/s there): grid probing, which moves between samples at four times fast.
    pub const GRID_FAST: f64 = 300.0;
    pub const GRID_SLOW: f64 = 90.0;
    pub const GRID_BACK: f64 = 1200.0;
    pub const GRID_TRAVEL: f64 = 1200.0;
    pub const GRID_HEIGHT: f64 = 2.0;
    /// `atc.margin_rate_mm_m`.
    pub const MARGIN_FEED: f64 = 1000.0;
    /// The 3D probing routines (M480): their defaults, and the speed override (M220 S10) they
    /// come down beside a side at.
    pub const ORIGIN_BALL: f64 = 2.0;
    pub const ORIGIN_DISTANCE: f64 = 20.0;
    pub const ORIGIN_DEPTH: f64 = 2.0;
    pub const ORIGIN_DESCENT: f64 = 0.1;
    /// Work Z the Z probe sets at its touch (`atc.probe.probe_height_mm`, unset).
    pub const PROBE_HEIGHT: f64 = 0.0;
    /// Samples the configured grid holds (`leveling-strategy.rectangular-grid.size`).
    pub const GRID_SIZE: f64 = 15.0;
}

const G_CODES: [f64; 9] = [10.0, 28.0, 32.0, 38.2, 38.3, 38.4, 38.5, 38.6, 53.0];
/// Tool changes and the firmware's automation, and codes of the Z1's NC that move nothing.
const M_CODES: [f64; 6] = [6.0, 370.0, 494.0, 494.1, 494.2, 495.0];

/// M480 with a subcode: the firmware's 3D probing, which `routine_of` tells apart by its text.
fn runs_origin(code: f64) -> bool {
    code.trunc() == ORIGIN_ROUTINE && code != ORIGIN_ROUTINE
}

type XY = [f64; 2];
/// A move's style: everything but where it ends.
type Style = FirmwareMove;

/// G0, at the seek rate in effect.
fn rapid() -> Style {
    FirmwareMove { rapid: true, ..FirmwareMove::default() }
}

/// G0 with the tool in the spindle.
fn rapid_with(tool: f64) -> Style {
    FirmwareMove { tool: Some(tool), ..rapid() }
}

/// A feed move at `feed` with what `by` says of the tool.
fn feed_with(by: &Style, feed: f64) -> Style {
    FirmwareMove { rapid: false, feed: Some(feed), ..by.clone() }
}

/// Whether a number counts as none: 0 or NaN.
fn falsy(value: f64) -> bool {
    value == 0.0 || value.is_nan()
}

/// What the Z1 reports for a tool it holds, as the tool change that asked for it left it.
fn holding(tool: f64) -> ToolStatus {
    ToolStatus { tool, target: tool }
}

/// The tool the Z1 reports with none measured in the spindle (M493.2 T-1).
const NO_TOOL: f64 = -1.0;

/// Whether a point stands on a box's footprint, as `solids::stands_under` has it.
fn stands_under(min: &Point3, max: &Point3, point: &Point3) -> bool {
    (min[0]..=max[0]).contains(&point[0]) && (min[1]..=max[1]).contains(&point[1])
}

/// Machine coordinates on a setup's bed, in the preview's coordinates, and what probing meets.
///
/// The Z1's machine coordinates are the spindle's, not a tool tip's: Z homes to the top of its
/// travel, machine Z 0 (`gamma_max 0`), and is negative downward to the soft limit `z_min` −102
/// (configZ1.default, MakeraInc/MakeraZ1Firmware b3a2e26a). At each tool change the firmware
/// measures the tool on the tool setter and keeps, per tool, the machine Z at which it met the
/// setter (ATCHandler.cpp; M499 reports it): a tool's tip at machine Z `m` is then `m − setter Z`
/// above the setter's top, so bed Z = m − setter Z (of the tool in the spindle) + the setter's
/// top above the bed (`MachineTable::setter`).
struct Z1Frame<'a> {
    setup: &'a FirmwareSetup,
    /// Anchor 1 in machine coordinates, and from there to the bed, whose origin it is.
    anchor: XY,
    shift: XY,
}

impl<'a> Z1Frame<'a> {
    fn new(setup: &'a FirmwareSetup) -> Self {
        let anchor = setup.table.origin;
        Self { setup, anchor, shift: [-anchor[0], -anchor[1]] }
    }

    /// Machine X and Y in the preview's coordinates.
    fn xy(&self, [x, y]: XY) -> XY {
        let [ox, oy, _] = self.setup.work_origin;
        [x + self.shift[0] - ox, y + self.shift[1] - oy]
    }

    fn machine_xy(&self, [x, y]: XY) -> XY {
        let [ox, oy, _] = self.setup.work_origin;
        [x - self.shift[0] + ox, y - self.shift[1] + oy]
    }

    /// A position of the table, given from anchor 1 (a point of the machine's model), in the
    /// preview's coordinates.
    fn at_table(&self, [dx, dy, _]: Point3) -> XY {
        self.xy([self.anchor[0] + dx, self.anchor[1] + dy])
    }

    /// Where a tool's tip is at machine Z, for the setter Z the machine reported for its tool;
    /// None without that reading.
    fn z(&self, machine_z: f64) -> Option<f64> {
        let setter_z = self.setup.setter_z?;
        Some(machine_z - setter_z + self.setup.table.setter[2] - self.setup.work_origin[2])
    }

    fn machine_z(&self, z: f64) -> Option<f64> {
        let setter_z = self.setup.setter_z?;
        Some(z + self.setup.work_origin[2] - self.setup.table.setter[2] + setter_z)
    }

    /// The boxes a probe meets on the bed: the stock's, and where the fixtures are solid.
    fn boxes(&self) -> impl Iterator<Item = (Point3, Point3)> + '_ {
        let FirmwareSetup { stock, solids, .. } = self.setup;
        stock
            .iter()
            .map(|stock| (stock.min, stock.max))
            .chain(solids.iter().map(|solid| (solid.min, solid.max)))
    }

    /// A point in the preview's coordinates, in table coordinates.
    fn on_table(&self, point: &Point3) -> Point3 {
        let [ox, oy, oz] = self.setup.work_origin;
        [point[0] + ox, point[1] + oy, point[2] + oz]
    }

    /// What a tool going straight down at `at` meets: the tool setter, else the highest top under
    /// it of the stock, the fixtures and what carries the stock, but for boxes wholly above the
    /// tool. A tool already in a box meets its top, above the tool.
    fn surface(&self, at: &Point3) -> f64 {
        let [x, y, _] = *at;
        let oz = self.setup.work_origin[2];
        let [setter_x, setter_y] = self.at_table(self.setup.table.setter);
        if (x - setter_x).hypot(y - setter_y) <= z1::SETTER_RADIUS {
            return self.setup.table.setter[2] - oz;
        }
        let bed = self.on_table(at);
        self.boxes()
            .filter(|(min, max)| stands_under(min, max, &bed) && min[2] < bed[2])
            .fold(self.setup.support_z, |highest, (_, max)| highest.max(max[2]))
            - oz
    }

    /// Where a ball of `radius` searching along X or Y by `distance` from `at` first comes to a
    /// side of the stock or a fixture beside it at its height: its centre the radius short of that
    /// side; None when it comes to none.
    fn side_contact(&self, at: &Point3, axis: usize, distance: f64, radius: f64) -> Option<f64> {
        let bed = self.on_table(at);
        let across = if axis == 0 { 1 } else { 0 };
        let direction = sign(distance);
        let nearest = self
            .boxes()
            .filter_map(|(min, max)| {
                let beside =
                    (min[across]..=max[across]).contains(&bed[across]) && bed[2] > min[2] && bed[2] < max[2];
                let contact = (if direction > 0.0 { min[axis] } else { max[axis] }) - direction * radius;
                let travel = (contact - bed[axis]) * direction;
                (beside && (0.0..=distance.abs()).contains(&travel)).then_some(travel)
            })
            .reduce(f64::min)?;
        Some(at[axis] + direction * nearest)
    }
}

/// One block's moves, from where the tool is.
struct Moves {
    list: Vec<FirmwareMove>,
    at: Point3,
}

impl Moves {
    fn new(at: Point3) -> Self {
        Self { list: vec![], at }
    }

    fn to(&mut self, end: Point3, style: &Style) {
        self.list.push(FirmwareMove { end, ..style.clone() });
        self.at = end;
    }

    /// Straight up or down to `z`.
    fn z(&mut self, z: f64, style: &Style) {
        self.to([self.at[0], self.at[1], z], style);
    }

    /// Over to `xy` at the current height.
    fn xy(&mut self, [x, y]: XY, style: &Style) {
        self.to([x, y, self.at[2]], style);
    }

    /// Where the tool is with one axis at `value`.
    fn axis(&self, index: usize, value: f64) -> Point3 {
        let mut point = self.at;
        point[index] = value;
        point
    }

    fn effect(self) -> FirmwareEffect {
        FirmwareEffect { moves: self.list, ..FirmwareEffect::default() }
    }
}

/// A G38 search from where the tool is: X, Y and Z are distances, in millimetres whatever the
/// units (ZProbe::probe_XYZ). Straight down it stops where it touches. Whether it searched: in
/// what it would touch already, the firmware halts instead.
fn search(frame: &Z1Frame<'_>, moves: &mut Moves, delta: Point3, style: &Style) -> bool {
    let [x, y, z] = moves.at;
    let mut end = [x + delta[0], y + delta[1], z + delta[2]];
    if falsy(delta[0]) && falsy(delta[1]) && delta[2] < 0.0 {
        let surface = frame.surface(&moves.at);
        if surface > z {
            return false;
        }
        end[2] = end[2].max(surface);
    }
    moves.to(end, &FirmwareMove { probing: true, ..style.clone() });
    true
}

/// A search along X or Y, at the probe's height: it stops where the ball first meets a side of
/// the stock or a fixture (`Z1Frame::side_contact`), or `side`, its radius short of it, when the
/// side is ahead within the search; otherwise it searches its whole distance. Whether it touched
/// a side.
fn side_search(
    frame: &Z1Frame<'_>,
    moves: &mut Moves,
    axis: usize,
    distance: f64,
    side: Option<f64>,
    radius: f64,
    style: &Style,
) -> bool {
    let from = moves.at[axis];
    let direction = sign(distance);
    let ahead =
        |contact: &f64| (contact - from) * direction >= 0.0 && (from + distance - contact) * direction >= 0.0;
    let nearest =
        [frame.side_contact(&moves.at, axis, distance, radius), side.map(|side| side - direction * radius)]
            .into_iter()
            .flatten()
            .filter(ahead)
            .map(|at| (at - from) * direction)
            .reduce(f64::min);
    let mut end = moves.at;
    end[axis] = match nearest {
        Some(nearest) => from + direction * nearest,
        None => from + distance,
    };
    moves.to(end, &FirmwareMove { probing: true, ..style.clone() });
    nearest.is_some()
}

/// One run of a 3D probing routine (`Z1Preview::origin_routine`): its moves, the work offset it
/// sets, and whether it touched what it searched for.
struct OriginRun<'f, 'a> {
    frame: &'f Z1Frame<'a>,
    moves: Moves,
    offset: Point3,
    start: Point3,
    radius: f64,
    reached: bool,
    /// Whether it touched the top, which sets work Z.
    touched: bool,
    rapid: Style,
    touch: Style,
    again: Style,
}

impl OriginRun<'_, '_> {
    /// A move's style once the routine has set work Z: the firmware makes it in the work
    /// coordinates set so far, from where the probe touched rather than from the setup's model.
    fn in_work(&self, style: &Style) -> Style {
        if self.touched {
            FirmwareMove { work_offset: Some(self.offset), ..style.clone() }
        } else {
            style.clone()
        }
    }

    // Each touch of the top sets work Z there (G10 L20 P0 Z0): the probe lifts from it and
    // touches again.
    fn top_touches(&mut self) -> bool {
        if !search(self.frame, &mut self.moves, [0.0, 0.0, z1::SEARCH], &self.touch) {
            return false;
        }
        self.offset[2] = self.moves.at[2];
        self.touched = true;
        let lift = self.in_work(&self.rapid);
        self.moves.z(self.moves.at[2] + z1::TOUCH_RETRACT, &lift);
        let touch = self.in_work(&self.touch);
        search(self.frame, &mut self.moves, [0.0, 0.0, z1::SEARCH], &touch);
        self.offset[2] = self.moves.at[2];
        self.moves.z(self.start[2], &self.rapid);
        true
    }

    fn side_search(&mut self, index: usize, reach: f64, side: Option<f64>, style: &Style) {
        let touched = side_search(self.frame, &mut self.moves, index, reach, side, self.radius, style);
        self.reached &= touched;
    }

    /// Two touches on a side, the retract between and after them, from where the probe is; a
    /// corner's side sets its origin (`origin`, from the contact) before the last retract.
    fn side_touches(
        &mut self,
        index: usize,
        first: f64,
        second: f64,
        side: impl Fn(f64) -> f64,
        origin: Option<&dyn Fn(f64) -> f64>,
    ) -> f64 {
        let touch = self.in_work(&self.touch);
        self.side_search(index, first, Some(side(first)), &touch);
        let back = -sign(first) * z1::TOUCH_RETRACT;
        let rapid = self.in_work(&self.rapid);
        self.moves.to(self.moves.axis(index, self.moves.at[index] + back), &rapid);
        let again = self.in_work(&self.again);
        self.side_search(index, second, Some(side(second)), &again);
        let contact = self.moves.at[index];
        if let Some(origin) = origin {
            self.offset[index] = origin(contact);
        }
        let rapid = self.in_work(&self.rapid);
        self.moves.to(self.moves.axis(index, self.moves.at[index] + back), &rapid);
        contact
    }
}

/// The Z1's firmware for one parse of a setup: which tool it holds (none at first, as Run clears
/// it so that the first change always runs), how its routines move and what it reports (`T:`).
/// Until the first change that is a tool the preview cannot tell: Run leaves the tool the machine
/// reports as it was.
struct Z1Preview {
    setup: FirmwareSetup,
    active: Option<f64>,
}

impl GCodeFirmware for Z1Preview {
    fn handles(&self, letter: char, code: f64) -> bool {
        if letter == 'G' {
            return G_CODES.contains(&code);
        }
        M_CODES.contains(&code) || runs_origin(code)
    }

    fn run(&mut self, block: &FirmwareBlock<'_>) -> Option<FirmwareEffect> {
        let mut moves = Moves::new(block.position);
        let g = |code: f64| block.g_codes.contains(&code);
        if block.m_codes.contains(&6.0) {
            return Some(self.change(block, moves));
        }
        if block.m_codes.contains(&495.0) {
            return self.automation(block, moves);
        }
        if block.m_codes.iter().any(|code| runs_origin(*code)) {
            return self.origin_probing(block);
        }
        if g(53.0) {
            return self.machine_move(block, moves);
        }
        if g(32.0) {
            return self.grid(block, &mut moves, None).then(|| moves.effect());
        }
        if block.g_codes.iter().any(|code| *code > 38.0 && *code < 39.0) {
            return Some(self.probe(block, moves));
        }
        if g(10.0) {
            return work_offset(block);
        }
        if g(28.0) {
            self.park(&mut moves, block.tool)?;
            return Some(moves.effect());
        }
        // M370, M494: compensation and the probe's laser.
        Some(FirmwareEffect::default())
    }

    /// `default_seek_rate`, which an F in G0 mode sets, and `default_feed_rate`.
    fn rates(&self) -> Option<FirmwareRates> {
        Some(FirmwareRates { seek: Z1_MOTION.defaults.seek, feed: Z1_MOTION.defaults.feed })
    }

    /// Tools the preview cannot tell: the one held, and the one last asked for.
    fn initial_status(&self) -> Option<ToolStatus> {
        let unknown = f64::from(UNKNOWN_TOOL);
        Some(ToolStatus { tool: unknown, target: unknown })
    }

    fn initial_position(&self) -> Option<Point3> {
        self.setup.start
    }
}

/// G10 L20: the current position becomes the given work coordinates.
fn work_offset(block: &FirmwareBlock<'_>) -> Option<FirmwareEffect> {
    let FirmwareBlock { words, position, scale, .. } = *block;
    if words.get('L') != Some(20.0) || ![0.0, 1.0].contains(&words.get('P').unwrap_or(0.0)) {
        return None;
    }
    let mut offset = block.offset;
    for (axis, letter) in ['X', 'Y', 'Z'].into_iter().enumerate() {
        if let Some(value) = words.get(letter) {
            offset[axis] = position[axis] - value * scale;
        }
    }
    Some(FirmwareEffect { offset: Some(offset), sets_work_z: words.has('Z'), ..FirmwareEffect::default() })
}

impl Z1Preview {
    fn new(setup: &FirmwareSetup) -> Self {
        Self { setup: setup.clone(), active: setup.tool.map(|tool| tool as f64) }
    }

    fn frame(&self) -> Z1Frame<'_> {
        Z1Frame::new(&self.setup)
    }

    /// Whether a probing routine started at `position` (the preview's coordinates) can reach the
    /// stock or a fixture: within the routine's search distances (`reach`) of one in X and Y.
    fn near_stock(&self, position: Point3, reach: XY) -> bool {
        let frame = self.frame();
        let at = frame.on_table(&position);
        frame.boxes().any(|(min, max)| {
            (0..2).all(|axis| at[axis] >= min[axis] - reach[axis] && at[axis] <= max[axis] + reach[axis])
        })
    }

    /// G53: X, Y and Z in machine coordinates, for this block only. A machine Z is placed only
    /// with the machine's reading of its tool setter; without one the block is left out.
    fn machine_move(&self, block: &FirmwareBlock<'_>, mut moves: Moves) -> Option<FirmwareEffect> {
        if block.motion != Some(0) && block.motion != Some(1) {
            return None;
        }
        let frame = self.frame();
        let FirmwareBlock { words, scale, .. } = *block;
        let value = |letter: char, current: f64| words.get(letter).map_or(current, |given| given * scale);
        let [x, y] = frame.machine_xy([moves.at[0], moves.at[1]]);
        let target = frame.xy([value('X', x), value('Y', y)]);
        let z = match words.get('Z') {
            Some(given) => frame.z(given * scale)?,
            None => moves.at[2],
        };
        // Its F sets the feed, as any move's does; without one it moves at the feed in effect.
        let feed = words.get('F').filter(|given| *given > 0.0).map(|given| given * scale);
        let style = if block.motion == Some(0) {
            rapid()
        } else {
            FirmwareMove { rapid: false, feed, ..FirmwareMove::default() }
        };
        moves.to([target[0], target[1], z], &style);
        Some(FirmwareEffect { feed, ..moves.effect() })
    }

    fn probe(&self, block: &FirmwareBlock<'_>, mut moves: Moves) -> FirmwareEffect {
        let words = block.words;
        let delta =
            [words.get('X').unwrap_or(0.0), words.get('Y').unwrap_or(0.0), words.get('Z').unwrap_or(0.0)];
        if delta.iter().all(|distance| *distance == 0.0) {
            return FirmwareEffect::default();
        }
        let feed = words.get('F').unwrap_or(z1::GRID_SLOW);
        search(
            &self.frame(),
            &mut moves,
            delta,
            &FirmwareMove { rapid: false, feed: Some(feed), ..FirmwareMove::default() },
        );
        moves.effect()
    }

    /// M480 (ATCHandler's fill_OutCorner_scripts, fill_InCorner_scripts, fill_InPocket_scripts and
    /// fill_OutPocket_scripts): the 3D probe finds a corner or centre from where it is and sets the
    /// work origin there. It touches the tops and sides of the stock and the fixtures as the setup
    /// places them (`Z1Frame::surface` and `side_contact`). What the setup does not have, such as
    /// a pocket, it takes to be where the work origin in effect is, as the setup's work origin
    /// belongs on it, when the routine reaches it from where it starts; otherwise where the
    /// routine is started for it (`origin_start_offset`): half the distances from the start for a
    /// corner, under it for a centre.
    fn origin_probing(&self, block: &FirmwareBlock<'_>) -> Option<FirmwareEffect> {
        let found = routine_of(block.text)?;
        let FirmwareBlock { words, position, offset, .. } = *block;
        let reach =
            [words.get('X').unwrap_or(z1::ORIGIN_DISTANCE), words.get('Y').unwrap_or(z1::ORIGIN_DISTANCE)];
        let (effect, reached) = self.origin_routine(block, found, [offset[0], offset[1]]);
        if reached || !self.near_stock(position, reach) {
            // Started away from the stock it touches nothing it finds: the work origin in effect
            // stays, so what comes after the probing is drawn where it was.
            return Some(effect);
        }
        let [x, y] = match found.corner {
            Some(corner) => origin_start_offset(found.routine, corner, reach),
            None => [0.0, 0.0],
        };
        Some(self.origin_routine(block, found, [position[0] - x, position[1] - y]).0)
    }

    /// The routine's moves from where the probe is, with what the setup does not have taken at
    /// `feature`: a corner's sides through it, a pocket's walls and a boss's sides half the
    /// distances either side of it. A side out of reach is searched for the whole distance; the
    /// flag says whether every search touched a side. A probe already in what its first top
    /// search would touch halts the machine, and the routine stops there.
    fn origin_routine(
        &self,
        block: &FirmwareBlock<'_>,
        found: LineRoutine,
        feature: XY,
    ) -> (FirmwareEffect, bool) {
        let FirmwareBlock { words, tool, .. } = *block;
        let [sign_x, sign_y] = distance_signs(found.corner);
        let radius = words.get('D').unwrap_or(z1::ORIGIN_BALL) / 2.0;
        let dx = sign_x * words.get('X').unwrap_or(z1::ORIGIN_DISTANCE);
        let dy = sign_y * words.get('Y').unwrap_or(z1::ORIGIN_DISTANCE);
        let dz = words.get('Z').unwrap_or(z1::ORIGIN_DEPTH);
        let frame = self.frame();
        let by = FirmwareMove { tool: Some(tool), ..FirmwareMove::default() };
        let rapid = rapid_with(tool);
        let down = FirmwareMove { seek_scale: Some(z1::ORIGIN_DESCENT), ..rapid.clone() };
        let mut run = OriginRun {
            frame: &frame,
            moves: Moves::new(block.position),
            offset: block.offset,
            start: block.position,
            radius,
            reached: true,
            touched: false,
            touch: feed_with(&by, z1::TOUCH_SLOW),
            again: feed_with(&by, z1::TOUCH_SLOW / 2.0),
            rapid: rapid.clone(),
        };
        let start = run.start;
        match found.routine {
            OriginStrategy::OutsideCorner => {
                if run.top_touches() {
                    run.moves.to(run.moves.axis(0, start[0] - dx), &rapid);
                    run.moves.z(run.offset[2] - dz, &down);
                    run.side_touches(0, dx, dx, |_| feature[0], Some(&|x: f64| x + sign(dx) * radius));
                    run.moves.z(start[2], &rapid);
                    run.moves.to(run.moves.axis(0, start[0]), &rapid);
                    run.moves.to(run.moves.axis(1, start[1] + dy), &rapid);
                    run.moves.z(run.offset[2] - dz, &down);
                    run.side_touches(1, -dy, -dy, |_| feature[1], Some(&|y: f64| y - sign(dy) * radius));
                    run.moves.z(start[2], &rapid);
                    run.moves.xy([run.offset[0], run.offset[1]], &rapid);
                }
            }
            OriginStrategy::InsideCorner => {
                if run.top_touches() {
                    run.moves.xy([start[0] + dx, start[1] - dy], &rapid);
                    run.moves.z(run.offset[2] - dz, &down);
                    let inside = run.moves.at[0];
                    run.side_touches(0, -dx, -dx, |_| feature[0], Some(&|x: f64| x - sign(dx) * radius));
                    let style = run.in_work(&rapid);
                    run.moves.to(run.moves.axis(0, inside), &style);
                    run.side_touches(1, dy, dy, |_| feature[1], Some(&|y: f64| y + sign(dy) * radius));
                    run.moves.z(start[2], &rapid);
                    run.moves.xy([run.offset[0], run.offset[1]], &rapid);
                }
            }
            OriginStrategy::PocketCenter => {
                for (index, reach) in [(0, dx), (1, dy)] {
                    if falsy(reach) {
                        continue;
                    }
                    let wall = |direction: f64| feature[index] + (sign(direction) * reach.abs()) / 2.0;
                    let minus = run.side_touches(index, -reach, -reach, wall, None);
                    let plus = run.side_touches(index, 2.0 * reach, reach, wall, None);
                    let middle = (minus + plus) / 2.0;
                    run.moves.to(run.moves.axis(index, middle), &rapid);
                    run.offset[index] = middle;
                }
            }
            OriginStrategy::BossCenter => {
                if run.top_touches() {
                    for (index, reach) in [(0, dx), (1, dy)] {
                        if falsy(reach) {
                            continue;
                        }
                        let side = |direction: f64| feature[index] - (sign(direction) * reach.abs()) / 2.0;
                        run.moves.to(run.moves.axis(index, run.moves.at[index] - reach), &rapid);
                        run.moves.z(run.offset[2] - dz, &down);
                        let minus = run.side_touches(index, reach, reach, side, None);
                        run.moves.z(start[2], &rapid);
                        run.moves.to(run.moves.axis(index, run.moves.at[index] + 2.0 * reach + 5.0), &rapid);
                        run.moves.z(run.offset[2] - dz, &down);
                        let plus = run.side_touches(index, -2.0 * reach, -reach, side, None);
                        run.moves.z(start[2], &rapid);
                        let middle = (minus + plus) / 2.0;
                        run.moves.to(run.moves.axis(index, middle), &rapid);
                        run.offset[index] = middle;
                    }
                }
            }
        }
        let effect =
            FirmwareEffect { offset: Some(run.offset), sets_work_z: run.touched, ..run.moves.effect() };
        (effect, run.reached)
    }

    /// G28 on the Z1 parks: up to the clearance, then over to its X and Y (ATCHandler). None
    /// without the machine's reading of its tool setter, which places the clearance.
    fn park(&self, moves: &mut Moves, tool: f64) -> Option<()> {
        let frame = self.frame();
        moves.z(frame.z(CLEARANCE_Z)?, &rapid_with(tool));
        moves.xy(frame.xy(z1::CLEARANCE), &rapid_with(tool));
        Some(())
    }

    /// M6: the manual tool change, then calibrating the new tool; a held tool changes nothing.
    fn change(&mut self, block: &FirmwareBlock<'_>, mut moves: Moves) -> FirmwareEffect {
        let next = block.selected_tool;
        if self.active == Some(next) {
            return FirmwareEffect { tool: Some(next), ..FirmwareEffect::default() };
        }
        self.tool_change(&mut moves, block.tool, next, false);
        self.active = Some(next);
        FirmwareEffect { tool: Some(next), status: Some(holding(next)), ..moves.effect() }
    }

    /// `fill_change_scripts` and `fill_cali_scripts`: up to the clearance and over to where the
    /// change waits for the user, then with the new tool over the tool setter, a fast touch, back,
    /// a slow touch and up to the safe height. Unless the firmware's automation changed it, back
    /// up to the clearance and over to where the change began. On the way to the change it
    /// reports the tool it held and the one asked for; from the user's confirmation no tool
    /// (M493.2 T-1) until calibration has measured the new one (M493.2 T<new>). Its moves are
    /// left out without the machine's reading of its tool setter, which places their heights.
    fn tool_change(&self, moves: &mut Moves, from: f64, to: f64, automation: bool) {
        let frame = self.frame();
        let (Some(clearance), Some(safe)) = (frame.z(CLEARANCE_Z), frame.z(z1::SAFE_Z)) else { return };
        let [x, y, _] = moves.at;
        // Before its first change, the Z1 reports a tool the preview cannot tell.
        let held = self.active.unwrap_or(f64::from(UNKNOWN_TOOL));
        let asked = FirmwareMove { status: Some(ToolStatus { tool: held, target: to }), ..rapid_with(from) };
        moves.z(clearance, &asked);
        moves.xy(
            frame.at_table(self.setup.table.tool_change),
            &FirmwareMove { wait: Some(Wait::Tool), ..asked.clone() },
        );
        let measuring = FirmwareMove {
            tool: Some(to),
            status: Some(ToolStatus { tool: NO_TOOL, target: to }),
            ..FirmwareMove::default()
        };
        let style = FirmwareMove { rapid: true, ..measuring.clone() };
        moves.z(clearance, &style);
        moves.xy(frame.at_table(self.setup.table.setter), &style);
        touches(&frame, moves, &measuring);
        moves.z(safe, &style);
        if automation {
            return;
        }
        let back = FirmwareMove { status: Some(holding(to)), ..rapid_with(to) };
        moves.z(clearance, &back);
        moves.xy([x, y], &back);
    }

    /// M495 (ATCHandler): changing to the probe first, then tracing the margin (C, D), the Z probe
    /// (O, F offsets from X, Y) and the grid (A, B, I, J, H) from X and Y in work coordinates, and
    /// with P going over X and Y. The probe stays where the routines leave it.
    fn automation(&mut self, block: &FirmwareBlock<'_>, mut moves: Moves) -> Option<FirmwareEffect> {
        let words = block.words;
        let (Some(x), Some(y)) = (words.get('X'), words.get('Y')) else {
            return Some(FirmwareEffect::default());
        };
        let margin = words.has('C') && words.has('D');
        let z_probe = words.has('O');
        // Without F, the Z probe is the fourth axis's: not followed.
        if z_probe && !words.has('F') {
            return None;
        }
        let leveling = ['A', 'B', 'I', 'J', 'H'].iter().all(|letter| words.has(*letter));
        let mut offset = block.offset;
        let [ox, oy, _] = block.offset;
        let work = move |vx: f64, vy: f64| -> XY { [vx + ox, vy + oy] };
        let probe = PROBE_TOOL as f64;
        let probes = margin || z_probe || leveling;
        // It changes to T0 first for a margin, and for its Z probe and grid unless T0 or the 3D
        // probe (T9999) is active.
        let held = |tool: i64| self.active == Some(tool as f64);
        let ready = held(PROBE_TOOL) || (!margin && held(PROBE_3D_TOOL));
        if probes && !ready {
            self.tool_change(&mut moves, block.tool, probe, true);
            self.active = Some(probe);
        }
        let frame = self.frame();
        // With a probe, it reports holding it, as its change left it.
        let by = match self.active.filter(|_| probes) {
            Some(held) => {
                FirmwareMove { tool: Some(held), status: Some(holding(held)), ..FirmwareMove::default() }
            }
            None => FirmwareMove { tool: Some(block.tool), ..FirmwareMove::default() },
        };
        // Without the machine's reading of its tool setter, which places the clearance, its
        // moves are left out.
        let Some(clearance) = frame.z(CLEARANCE_Z) else {
            return Some(FirmwareEffect { tool: by.tool, status: by.status, ..FirmwareEffect::default() });
        };
        let style = FirmwareMove { rapid: true, ..by.clone() };
        if margin {
            let [left, front] = work(x, y);
            let [right, back] = work(words.get('C').unwrap_or(0.0), words.get('D').unwrap_or(0.0));
            let trace = feed_with(&by, z1::MARGIN_FEED);
            moves.z(clearance, &style);
            moves.xy([left, front], &style);
            moves.xy([left, back], &trace);
            moves.xy([right, back], &trace);
            moves.xy([right, front], &trace);
            moves.xy([left, front], &trace);
        }
        if z_probe {
            moves.z(clearance, &style);
            moves.xy(work(x + words.get('O').unwrap_or(0.0), y + words.get('F').unwrap_or(0.0)), &style);
            touches(&frame, &mut moves, &by);
            offset[2] = moves.at[2] - z1::PROBE_HEIGHT;
            moves.z(moves.at[2] + z1::TOUCH_RETRACT, &style);
        }
        if leveling {
            moves.xy(work(x, y), &style);
            let mut grid = BlockWords::default();
            grid.set('R', 1.0);
            grid.set('X', 0.0);
            grid.set('Y', 0.0);
            for letter in ['A', 'B', 'I', 'J', 'H'] {
                if let Some(value) = words.get(letter) {
                    grid.set(letter, value);
                }
            }
            self.grid(&FirmwareBlock { words: &grid, tool: probe, ..*block }, &mut moves, by.status);
        }
        if words.has('P') {
            moves.z(clearance, &style);
            moves.xy(work(x, y), &style);
        }
        Some(FirmwareEffect {
            offset: Some(offset),
            sets_work_z: z_probe,
            tool: by.tool,
            status: by.status,
            ..moves.effect()
        })
    }

    /// G32 R1 (CartGridStrategy::doProbe): from the probe's position offset by X and Y, over the
    /// grid's start at its height, a fast touch and back, then down to H above that touch. It
    /// probes the start once more, then every sample in turn: over it at that height, down to it
    /// slowly and back. False for grids the preview does not follow. The firmware reports `status`
    /// while it probes, its status before the block when None.
    fn grid(&self, block: &FirmwareBlock<'_>, moves: &mut Moves, status: Option<ToolStatus>) -> bool {
        let words = block.words;
        if words.get('R') != Some(1.0) {
            return false;
        }
        let columns = words.get('I').unwrap_or(z1::GRID_SIZE);
        let rows = words.get('J').unwrap_or(z1::GRID_SIZE);
        let (Some(dx), Some(dy), Some(width), Some(depth)) =
            (words.get('X'), words.get('Y'), words.get('A'), words.get('B'))
        else {
            return true;
        };
        // The firmware refuses these before it moves.
        if falsy(width)
            || falsy(depth)
            || columns < 2.0
            || rows < 2.0
            || columns * rows > z1::GRID_SIZE * z1::GRID_SIZE
        {
            return true;
        }
        let frame = self.frame();
        let start = [moves.at[0] + dx, moves.at[1] + dy];
        let from = moves.at[2];
        let style = |probe_point: usize, feed: f64, probing: bool| FirmwareMove {
            rapid: false,
            feed: Some(feed),
            tool: Some(block.tool),
            probe_point: Some(probe_point),
            status,
            probing,
            ..FirmwareMove::default()
        };
        moves.xy(start, &style(0, z1::GRID_FAST, false));
        let first = frame.surface(&moves.at);
        // Already down on the surface, the firmware stops.
        if first > from {
            return true;
        }
        moves.z(first, &style(0, z1::GRID_FAST, true));
        moves.z(from, &style(0, z1::GRID_BACK, false));
        let height = first + words.get('H').unwrap_or(z1::GRID_HEIGHT);
        moves.z(height, &style(0, z1::GRID_FAST, false));
        // Whether it probed: a sample in a fixture taller than the grid's height halts the machine.
        let probe_at = |moves: &mut Moves, probe_point: usize| {
            let surface = frame.surface(&moves.at);
            if surface > moves.at[2] {
                return false;
            }
            moves.z(surface, &style(probe_point, z1::GRID_SLOW, true));
            moves.z(height, &style(probe_point, z1::GRID_BACK, false));
            true
        };
        if !probe_at(moves, 0) {
            return true;
        }
        for (index, sample) in grid_samples(start, [width, depth], [columns, rows]).into_iter().enumerate() {
            moves.xy(sample, &style(index, z1::GRID_TRAVEL, false));
            if !probe_at(moves, index) {
                break;
            }
        }
        true
    }
}

/// A fast touch, back off, a slow touch: calibration's and the Z probe's (G38 distances), with
/// what `by` says of the tool.
fn touches(frame: &Z1Frame<'_>, moves: &mut Moves, by: &Style) {
    search(frame, moves, [0.0, 0.0, z1::SEARCH], &feed_with(by, z1::TOUCH_FAST));
    moves.z(moves.at[2] + z1::TOUCH_RETRACT, &FirmwareMove { rapid: true, ..by.clone() });
    search(frame, moves, [0.0, 0.0, -1.0 - z1::TOUCH_RETRACT], &feed_with(by, z1::TOUCH_SLOW));
}

fn preview(setup: &FirmwareSetup) -> Box<dyn GCodeFirmware> {
    Box::new(Z1Preview::new(setup))
}

fn table_position(setup: &FirmwareSetup, [x, y, z]: Point3) -> Option<Point3> {
    let frame = Z1Frame::new(setup);
    let [ox, oy, oz] = setup.work_origin;
    let [bed_x, bed_y] = frame.xy([x, y]);
    Some([bed_x + ox, bed_y + oy, frame.z(z)? + oz])
}

fn machine_position(setup: &FirmwareSetup, [x, y, z]: Point3) -> Option<Point3> {
    let frame = Z1Frame::new(setup);
    let [ox, oy, oz] = setup.work_origin;
    let [machine_x, machine_y] = frame.machine_xy([x - ox, y - oy]);
    Some([machine_x, machine_y, frame.machine_z(z - oz)?])
}

/// The Z1's firmware (1.1.2), as the preview follows how it moves. Homed to each axis's maximum,
/// then back off it by `<axis>_homing_retract_mm` (1 mm).
pub fn z1_firmware() -> FirmwareModel {
    FirmwareModel {
        preview,
        table_position,
        machine_position,
        home: [-1.0, -1.0, -1.0],
        motion: Z1_MOTION.clone(),
    }
}
