//! Reading a program into the preview.

use crate::block::{NcBlockProblem, read_nc_block};

use crate::codes::{
    AXES, CLEAR_POSITION, DWELL, FEED_OVERRIDE, MACHINE_COORDINATES, PROGRAM_END, SET_POSITION, TOOL_CHANGE,
};
use crate::modal_state::{initial_modal_state, next_modal_state};

use super::arc::{ARC_PLANES, arc_plane, arc_points};
use super::preview::{KNOWN_WORDS, Kind, Preview, Tools, follows, unclaimed};
use super::source::{MAX_PROGRAM_LINES, source_lines};
use super::types::{
    BlockWords, FirmwareBlock, GCodeBounds, GCodeFirmware, GCodeProgram, ProgramOffset, UnreadableLines,
};

/// Reads a program for the preview: its moves, in millimetres and mm/min, with a machine's
/// firmware placing the codes it reads its own way. `file_name` is "untitled.nc" when None.
pub fn parse_gcode(
    source: &str,
    file_name: Option<&str>,
    mut firmware: Option<&mut dyn GCodeFirmware>,
) -> GCodeProgram {
    let lines = source_lines(source);
    let mut first_unreadable: Option<(usize, NcBlockProblem)> = None;
    let mut unreadable_count = 0;
    let rates = firmware.as_ref().and_then(|firmware| firmware.rates());
    let mut preview = Preview {
        segments: Vec::new(),
        tools: Tools::default(),
        position: firmware.as_ref().and_then(|firmware| firmware.initial_position()).unwrap_or([0.0; 3]),
        offset: [0.0; 3],
        offsets: vec![ProgramOffset { segment: 0, offset: [0.0; 3], sets_work_z: false }],
        rates,
        seek: rates.map(|rates| rates.seek),
        seek_set: false,
        feed: None,
        feed_override: 1.0,
        tool: 1.0,
        spindle: 0.0,
        spindle_running: false,
        status: firmware.as_ref().and_then(|firmware| firmware.initial_status()),
        segment_limit: false,
    };
    let mut state = initial_modal_state();
    let mut stopped = false;
    let mut words = BlockWords::default();
    let mut g_codes: Vec<f64> = Vec::new();
    let mut m_codes: Vec<f64> = Vec::new();

    for (index, text) in lines.iter().enumerate().take(MAX_PROGRAM_LINES) {
        if stopped || preview.segment_limit {
            break;
        }
        let line = index + 1;
        let block = read_nc_block(text);
        // A line that cannot run is not drawn: the setup reports it instead.
        if let Some(problem) = block.problem {
            first_unreadable.get_or_insert((line, problem));
            unreadable_count += 1;
            continue;
        }
        if block.words.is_empty() || block.message.is_some() {
            continue;
        }
        words.clear();
        g_codes.clear();
        m_codes.clear();
        for word in &block.words {
            match word.letter {
                'G' => g_codes.push(word.value),
                'M' => m_codes.push(word.value),
                letter => words.set(letter, word.value),
            }
        }
        // Codes the machine's firmware reads its own way leave their block to it.
        let handles = |letter: char, code: f64| {
            firmware.as_ref().is_some_and(|firmware| firmware.handles(letter, code))
        };
        let claimed = g_codes.iter().filter(|g| handles('G', **g)).count()
            + m_codes.iter().filter(|m| handles('M', **m)).count();
        state = if claimed == 0 {
            next_modal_state(&state, &block)
        } else {
            next_modal_state(&state, &unclaimed(&block, handles))
        };
        let mut omit_motion = false;
        let mut coordinate_set = false;
        for &g in &g_codes {
            if handles('G', g) {
                continue;
            }
            if g == DWELL {
                omit_motion = true;
            } else if g == SET_POSITION {
                coordinate_set = true;
                omit_motion = true;
            } else if g == CLEAR_POSITION {
                preview.set_offset([0.0; 3], false);
                omit_motion = true;
            } else if !follows(g) {
                // Anything else is not followed: its block is left out, and a canned cycle's
                // coordinates after it too, which the interpreter leaves without a motion mode.
                omit_motion = true;
            }
        }
        // Where G0 has its own rate, a block starting with F is G1's, as Smoothieware reads it.
        if preview.seek.is_some()
            && g_codes.is_empty()
            && block.words.iter().find(|word| word.letter != 'N').map(|word| word.letter) == Some('F')
        {
            state.motion = Some(1);
        }
        let motion = state.motion;
        let scale = if state.units == Some(20) { 25.4 } else { 1.0 };
        let absolute = state.distance != Some(91);
        let plane = arc_plane(state.plane.unwrap_or(17)).unwrap_or(&ARC_PLANES[0]);
        let selected_tool = state.selected_tool.unwrap_or(1.0);
        // A block the firmware claims has F as the firmware reads it, such as a probing feed.
        if let Some(feed) = words.get('F')
            && claimed == 0
        {
            let value = feed * scale;
            if value > 0.0 && value.is_finite() {
                if preview.seek.is_some() && motion == Some(0) {
                    preview.seek = Some(value);
                    preview.seek_set = true;
                } else {
                    preview.feed = Some(value);
                }
            }
        }
        preview.spindle = state.spindle_speed.map_or(0.0, |speed| speed.max(0.0));
        preview.spindle_running = state.spindle_on;
        for &m in &m_codes {
            if handles('M', m) {
                continue;
            }
            if m == TOOL_CHANGE {
                preview.tool = selected_tool;
                preview.tools.add(selected_tool);
            } else if PROGRAM_END.contains(&m) {
                stopped = true;
            } else if m == FEED_OVERRIDE {
                // A feed override, in percent of the programmed feed.
                if let Some(over) = words.get('S')
                    && over > 0.0
                {
                    preview.feed_override = over / 100.0;
                }
            }
        }
        if claimed > 0
            && let Some(firmware) = firmware.as_deref_mut()
        {
            let effect = firmware.run(&FirmwareBlock {
                line,
                text,
                g_codes: &g_codes,
                m_codes: &m_codes,
                words: &words,
                position: preview.position,
                scale,
                absolute,
                offset: preview.offset,
                motion,
                feed: preview.feed,
                tool: preview.tool,
                selected_tool,
            });
            // A block the preview cannot follow is left out.
            let Some(effect) = effect else { continue };
            // In machine coordinates (G53) alone, its moves are its own; any other code runs a
            // routine.
            let own = claimed == 1
                && g_codes.contains(&MACHINE_COORDINATES)
                && firmware.handles('G', MACHINE_COORDINATES);
            let kind = if own { Kind::Machine } else { Kind::Routine };
            for made in &effect.moves {
                preview.append(made.end, made.rapid, line, Some(made), Some(kind));
            }
            if effect.offset.is_some() || effect.sets_work_z {
                preview.set_offset(effect.offset.unwrap_or(preview.offset), effect.sets_work_z);
            }
            if let Some(feed) = effect.feed {
                preview.feed = Some(feed);
            }
            if let Some(tool) = effect.tool {
                preview.tool = tool;
                preview.tools.add(tool);
            }
            if let Some(status) = effect.status {
                preview.status = Some(status);
            }
            continue;
        }
        // Words the preview does not know leave the block out.
        if words.letters().any(|letter| !KNOWN_WORDS.contains(&letter)) {
            omit_motion = true;
        }
        if coordinate_set {
            let mut next = preview.offset;
            for (axis, letter) in AXES.iter().enumerate() {
                if let Some(value) = words.get(*letter) {
                    next[axis] = preview.position[axis] - value * scale;
                }
            }
            preview.set_offset(next, words.has('Z'));
        }
        let has_axes = AXES.iter().any(|axis| words.has(*axis));
        let has_arc = motion == Some(2) || motion == Some(3);
        if omit_motion
            || (!has_axes && !(has_arc && ['I', 'J', 'K', 'R'].iter().any(|word| words.has(*word))))
        {
            continue;
        }
        // Coordinates without a motion mode are left out.
        let Some(mode) = motion else { continue };
        let mut target = preview.position;
        for (axis, letter) in AXES.iter().enumerate() {
            if let Some(value) = words.get(*letter) {
                target[axis] = if absolute {
                    value * scale + preview.offset[axis]
                } else {
                    preview.position[axis] + value * scale
                };
            }
        }
        if !target.iter().all(|value| value.is_finite()) {
            continue;
        }
        if has_arc {
            // Only arcs with relative centres are drawn; the tool still ends at the target.
            let points = if !state.absolute_centres {
                arc_points(&preview.position, &target, mode == 2, &words, scale, plane)
            } else {
                None
            };
            let Some(points) = points else {
                preview.position = target;
                continue;
            };
            for point in points {
                preview.append(point, false, line, None, Some(Kind::Arc));
            }
        } else {
            preview.append(target, mode == 0, line, None, None);
        }
    }

    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for segment in &preview.segments {
        for axis in 0..3 {
            min[axis] = min[axis].min(segment.start[axis]).min(segment.end[axis]);
            max[axis] = max[axis].max(segment.start[axis]).max(segment.end[axis]);
        }
    }
    if preview.segments.is_empty() {
        min = [0.0; 3];
        max = [0.0; 3];
    }
    let mut tools = preview.tools.list;
    tools.sort_by(f64::total_cmp);
    GCodeProgram {
        name: file_name.unwrap_or("untitled.nc").to_owned(),
        source: source.to_owned(),
        line_count: lines.len(),
        lines,
        segments: preview.segments,
        bounds: GCodeBounds { min, max, size: [max[0] - min[0], max[1] - min[1], max[2] - min[2]] },
        tools,
        unreadable: first_unreadable.map(|(line, problem)| UnreadableLines {
            line,
            problem,
            count: unreadable_count,
        }),
        offsets: preview.offsets,
    }
}
