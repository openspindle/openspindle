//! The Z1's program rules: what it does not run as written, on the generic
//! rule runner, each with the fixes that make a program run as meant.

use openspindle_nc::block::{NcBlock, NcBlockProblem, NcWord, is_space};
use openspindle_rules::{RuleFixes, RuleText};

use crate::diagnostics::RuleFixResolution;
use crate::rules::stages::{ProgramFix, ProgramStage, ProgramSubject, StageRule};
use openspindle_nc::gcode::{arc_plane, radius_arc_centre};
use openspindle_nc::modal_state::{initial_modal_state, next_modal_state};
use openspindle_nc::numbers::{fixed, number_text, parse_number, trim_space};
use openspindle_nc::program_lines::{
    ProgramLines, WordEdit, code_of, drop_words, edit_words, lines_with, program_lines,
};

/// A word as the fixes write it: up to four decimals, without trailing zeros.
fn word(letter: char, value: f64) -> String {
    let rounded = parse_number(&fixed(value, 4));
    let rounded = if rounded.is_nan() || rounded == 0.0 { 0.0 } else { rounded };
    format!("{letter}{}", number_text(rounded))
}

fn is_code(item: &NcWord, letter: char, value: f64) -> bool {
    item.letter == letter && item.value == value
}

/// One-based lines, as rules locate them.
fn rule_lines(lines: Vec<usize>) -> Vec<u64> {
    lines.into_iter().map(|line| line as u64).collect()
}

/// A program with its lines changed by a fix; lines keep their numbers.
fn with_lines(subject: &ProgramSubject, lines: &[String]) -> ProgramSubject {
    ProgramSubject { program: program_lines(&lines.join("\n")), start: subject.start.clone() }
}

/// A list of codes in a sentence: "G40 and G49", "G40, G49 and G80".
fn codes_text(codes: &[String]) -> String {
    match codes.split_last() {
        Some((last, before)) if !before.is_empty() => format!("{} and {last}", before.join(", ")),
        Some((last, _)) => last.clone(),
        None => String::new(),
    }
}

/// The distinct codes among `candidates` a program uses, in the order given.
fn used_codes(program: &ProgramLines, candidates: &[&str]) -> Vec<String> {
    let mut used = vec![false; candidates.len()];
    for block in program.blocks.iter().filter(|block| block.problem.is_none()) {
        for item in &block.words {
            let code = code_of(item);
            if let Some(index) = candidates.iter().position(|candidate| *candidate == code) {
                used[index] = true;
            }
        }
    }
    candidates.iter().zip(used).filter(|(_, used)| *used).map(|(code, _)| (*code).to_owned()).collect()
}

/// Whether a word is one of `codes`.
fn is_one_of(item: &NcWord, codes: &[&str]) -> bool {
    codes.contains(&code_of(item).as_str())
}

/// The lines that use one of `codes`.
fn code_lines(program: &ProgramLines, codes: &[&str]) -> Vec<u64> {
    rule_lines(lines_with(program, |item, _| is_one_of(item, codes)))
}

/// Dropping `codes` from a program, `label` and `description` saying what it does.
fn drop_fix(label: String, description: &str) -> Vec<ProgramFix> {
    vec![ProgramFix { resolution: RuleFixResolution::Drop, label, description: description.to_owned() }]
}

/// A program without `codes`, and without the words of `letters` on their blocks (G43's H).
fn without_codes(subject: &ProgramSubject, codes: &[&str], letters: &[char]) -> ProgramSubject {
    let lines = drop_words(&subject.program, |item, block| {
        is_one_of(item, codes)
            || (letters.contains(&item.letter) && block.words.iter().any(|word| is_one_of(word, codes)))
    });
    with_lines(subject, &lines)
}

fn is_spindle_reverse(item: &NcWord, _block: &NcBlock) -> bool {
    is_code(item, 'M', 4.0)
}

fn spindle_reverse() -> StageRule<ProgramStage> {
    StageRule::<ProgramStage>::error(
        "spindle-reverse",
        "Spindle Reverse (M4)",
        "The Z1's spindle turns clockwise only. It ignores M4, so the spindle stays off while the program cuts.",
        |subject, _| lines_with(&subject.program, is_spindle_reverse).is_empty(),
        |_| RuleText::problem("The Z1 ignores M4, so the spindle stays off."),
    )
    .locate(|subject| rule_lines(lines_with(&subject.program, is_spindle_reverse)))
    .fixes(RuleFixes {
        offer: |_| {
            vec![
                ProgramFix {
                    resolution: RuleFixResolution::Replace,
                    label: "Replace with M3".to_owned(),
                    description: "Start the spindle clockwise instead.".to_owned(),
                },
                ProgramFix {
                    resolution: RuleFixResolution::Drop,
                    label: "Drop M4".to_owned(),
                    description: "The spindle stays off.".to_owned(),
                },
            ]
        },
        apply: Some(|subject, fix| {
            let program = &subject.program;
            let text = if fix.resolution == RuleFixResolution::Replace { "M3" } else { "" };
            let lines: Vec<String> = program
                .lines
                .iter()
                .enumerate()
                .map(|(index, line)| {
                    let edits: Vec<WordEdit> = program
                        .blocks
                        .get(index)
                        .filter(|block| block.problem.is_none())
                        .map(|block| {
                            block
                                .words
                                .iter()
                                .filter(|item| is_code(item, 'M', 4.0))
                                .map(|item| WordEdit { word: *item, text: text.to_owned() })
                                .collect()
                        })
                        .unwrap_or_default();
                    if edits.is_empty() { line.clone() } else { edit_words(line, &edits) }
                })
                .collect();
            with_lines(subject, &lines)
        }),
    })
}

const RELATIVE_CENTRES: &[&str] = &["G91.1"];

fn relative_centres() -> StageRule<ProgramStage> {
    StageRule::<ProgramStage>::error(
        "relative-arc-centres",
        "Relative Arc Centres (G91.1)",
        "The Z1 reads G91.1 as G91, so the moves after it are taken as distances. Its arc centres are always offsets from the arc's start, which G91.1 asks for.",
        |subject, _| code_lines(&subject.program, RELATIVE_CENTRES).is_empty(),
        |_| RuleText::problem("The Z1 reads G91.1 as G91, so the moves after it are taken as distances."),
    )
    .locate(|subject| code_lines(&subject.program, RELATIVE_CENTRES))
    .fixes(RuleFixes {
        offer: |_| drop_fix("Drop G91.1".to_owned(), "Arc centres stay offsets and moves stay absolute."),
        apply: Some(|subject, _| without_codes(subject, RELATIVE_CENTRES, &[])),
    })
}

/// How `centre_offsets` changes arcs.
#[derive(Clone, Copy, PartialEq, Eq)]
enum CentreConversion {
    Radius,
    Absolute,
}

/// Each arc's centre as an offset from where it starts: arcs given by R get the centre their
/// radius describes, and with `Absolute`, centres given as positions (G90.1) are converted.
/// Arcs whose start is unknown, or whose radius cannot reach, stay as they are.
fn centre_offsets(program: &ProgramLines, convert: CentreConversion) -> Vec<String> {
    let mut state = initial_modal_state();
    program
        .lines
        .iter()
        .enumerate()
        .map(|(index, line)| {
            let Some(block) = program.blocks.get(index) else { return line.clone() };
            let before = state;
            state = next_modal_state(&state, block);
            if block.problem.is_some() {
                return line.clone();
            }
            let Some(motion) = state.motion.filter(|motion| *motion == 2 || *motion == 3) else {
                return line.clone();
            };
            let Some(plane) = arc_plane(state.plane.unwrap_or(17)) else { return line.clone() };
            let [centre_u, centre_v] = plane.centre;
            let start = before.position;
            let end = state.position;
            if !start.iter().chain(end.iter()).all(|value| value.is_finite()) {
                return line.clone();
            }
            if convert == CentreConversion::Radius {
                let radius = block.words.iter().find(|item| item.letter == 'R');
                let has_centre = block.words.iter().any(|item| ['I', 'J', 'K'].contains(&item.letter));
                let Some(radius) = radius.filter(|_| !has_centre) else { return line.clone() };
                let Some(centre) = radius_arc_centre(&start, &end, radius.value, motion == 2, plane) else {
                    return line.clone();
                };
                let [u, v, _] = plane.axes;
                return edit_words(
                    line,
                    &[WordEdit {
                        word: *radius,
                        text: format!(
                            "{} {}",
                            word(centre_u, centre[0] - start[u]),
                            word(centre_v, centre[1] - start[v])
                        ),
                    }],
                );
            }
            // A G90.1 on the arc's own block applies to it.
            if !state.absolute_centres {
                return line.clone();
            }
            let edits: Vec<WordEdit> = block
                .words
                .iter()
                .filter_map(|item| {
                    let axis = match item.letter {
                        'I' => 0,
                        'J' => 1,
                        'K' => 2,
                        _ => return None,
                    };
                    Some(WordEdit { word: *item, text: word(item.letter, item.value - start[axis]) })
                })
                .collect();
            if edits.is_empty() { line.clone() } else { edit_words(line, &edits) }
        })
        .collect()
}

fn is_absolute_centres(item: &NcWord, _block: &NcBlock) -> bool {
    is_code(item, 'G', 90.1)
}

fn absolute_centres() -> StageRule<ProgramStage> {
    StageRule::<ProgramStage>::error(
        "absolute-arc-centres",
        "Absolute Arc Centres (G90.1)",
        "The Z1 reads G90.1 as G90 and always takes I, J and K as offsets from the arc's start, so arcs after it turn around the wrong centre.",
        |subject, _| lines_with(&subject.program, is_absolute_centres).is_empty(),
        |_| {
            RuleText::problem(
                "The Z1 takes I, J and K as offsets, so arcs after G90.1 turn around the wrong centre.",
            )
        },
    )
    .locate(|subject| rule_lines(lines_with(&subject.program, is_absolute_centres)))
    .fixes(RuleFixes {
        offer: |_| {
            vec![ProgramFix {
                resolution: RuleFixResolution::Replace,
                label: "Convert the Arc Centres".to_owned(),
                description:
                    "Give each arc after it its centre as an offset from its start, and drop G90.1."
                        .to_owned(),
            }]
        },
        apply: Some(|subject, _| {
            // Read again: the conversion moved the words of the lines it rewrote.
            let converted =
                program_lines(&centre_offsets(&subject.program, CentreConversion::Absolute).join("\n"));
            with_lines(subject, &drop_words(&converted, is_absolute_centres))
        }),
    })
}

/// Lines of arcs given by R alone, in G2 or G3 set on their block or before it.
fn radius_arc_lines(program: &ProgramLines) -> Vec<u64> {
    let mut lines = vec![];
    let mut state = initial_modal_state();
    for (index, block) in program.blocks.iter().enumerate() {
        state = next_modal_state(&state, block);
        if block.problem.is_none()
            && matches!(state.motion, Some(2 | 3))
            && block.words.iter().any(|item| item.letter == 'R')
            && !block.words.iter().any(|item| ['I', 'J', 'K'].contains(&item.letter))
        {
            lines.push(index as u64 + 1);
        }
    }
    lines
}

fn radius_arcs() -> StageRule<ProgramStage> {
    StageRule::<ProgramStage>::error(
        "radius-arcs",
        "Arcs Given by a Radius (R)",
        "The Z1 takes an arc's centre only from I, J and K, so an arc given by R has no centre.",
        |subject, _| radius_arc_lines(&subject.program).is_empty(),
        |_| {
            RuleText::problem(
                "The Z1 takes an arc's centre only from I, J and K, so arcs given by R have none.",
            )
        },
    )
    .locate(|subject| radius_arc_lines(&subject.program))
    .fixes(RuleFixes {
        offer: |_| {
            vec![ProgramFix {
                resolution: RuleFixResolution::Replace,
                label: "Replace R with I, J and K".to_owned(),
                description: "Give each arc the centre its radius describes.".to_owned(),
            }]
        },
        apply: Some(|subject, _| {
            with_lines(subject, &centre_offsets(&subject.program, CentreConversion::Radius))
        }),
    })
}

const MODE_CANCELS: &[&str] = &["G40", "G49", "G80"];

fn mode_cancels() -> StageRule<ProgramStage> {
    StageRule::<ProgramStage>::warning(
        "mode-cancels",
        "Mode Cancels (G40, G49, G80)",
        "G40, G49 and G80 cancel cutter compensation, tool length offsets and canned cycles. The Z1 has none of them and does nothing with these codes, but operations that contain them do not combine.",
        |subject, _| code_lines(&subject.program, MODE_CANCELS).is_empty(),
        |failure| {
            let used = used_codes(&failure.first.program, MODE_CANCELS);
            let codes = codes_text(&used);
            RuleText::problem(if used.len() == 1 {
                format!("{codes} does nothing on the Z1, but an operation with it does not combine with others.")
            } else {
                format!("{codes} do nothing on the Z1, but an operation with them does not combine with others.")
            })
        },
    )
    .configurable()
    .locate(|subject| code_lines(&subject.program, MODE_CANCELS))
    .fixes(RuleFixes {
        offer: |failure| {
            let used = used_codes(&failure.first.program, MODE_CANCELS);
            drop_fix(format!("Drop {}", codes_text(&used)), "Nothing the machine does changes.")
        },
        apply: Some(|subject, _| without_codes(subject, MODE_CANCELS, &[])),
    })
}

const TOOL_LENGTH_OFFSETS: &[&str] = &["G43"];

fn tool_length_offsets() -> StageRule<ProgramStage> {
    StageRule::<ProgramStage>::warning(
        "tool-length-offsets",
        "Tool Length Offsets (G43)",
        "The Z1 measures each tool at its tool change and applies its length itself. It does not know G43.",
        |subject, _| code_lines(&subject.program, TOOL_LENGTH_OFFSETS).is_empty(),
        |_| RuleText::problem("The Z1 does not know G43: it measures each tool at its tool change instead."),
    )
    .configurable()
    .locate(|subject| code_lines(&subject.program, TOOL_LENGTH_OFFSETS))
    .fixes(RuleFixes {
        offer: |_| drop_fix("Drop G43 and H".to_owned(), "Moves on the same lines run as programmed."),
        apply: Some(|subject, _| without_codes(subject, TOOL_LENGTH_OFFSETS, &['H'])),
    })
}

const CUTTER_COMPENSATION: &[&str] = &["G41", "G42"];

fn cutter_compensation() -> StageRule<ProgramStage> {
    StageRule::<ProgramStage>::warning(
        "cutter-compensation",
        "Cutter Compensation (G41, G42)",
        "The Z1 has no cutter radius compensation: it cuts the programmed path, not one offset by the tool's radius.",
        |subject, _| code_lines(&subject.program, CUTTER_COMPENSATION).is_empty(),
        |_| {
            RuleText::problem(
                "The Z1 has no cutter compensation: it cuts the programmed path, not one offset by the tool's radius.",
            )
        },
    )
    .configurable()
    .locate(|subject| code_lines(&subject.program, CUTTER_COMPENSATION))
    .fixes(RuleFixes {
        offer: |failure| {
            let mut codes = used_codes(&failure.first.program, CUTTER_COMPENSATION);
            codes.push("D".to_owned());
            drop_fix(format!("Drop {}", codes_text(&codes)), "The path is cut as programmed.")
        },
        apply: Some(|subject, _| without_codes(subject, CUTTER_COMPENSATION, &['D'])),
    })
}

const ERASES_STORED_DATA: &[&str] = &["M498.2"];

fn erases_stored_data() -> StageRule<ProgramStage> {
    StageRule::<ProgramStage>::error(
        "erase-stored-data",
        "Erase Stored Tool Data (M498.2)",
        "M498.2 zeroes the tool number, the tool lengths and the G54 offsets the Z1 saves: the work offset and the tool reference probing set are lost.",
        |subject, _| code_lines(&subject.program, ERASES_STORED_DATA).is_empty(),
        |_| RuleText::problem("M498.2 erases the tool data and work offsets the Z1 saves."),
    )
    .locate(|subject| code_lines(&subject.program, ERASES_STORED_DATA))
    .fixes(RuleFixes {
        offer: |_| drop_fix("Drop M498.2".to_owned(), "Nothing the machine cuts changes."),
        apply: Some(|subject, _| without_codes(subject, ERASES_STORED_DATA, &[])),
    })
}

/// The firmware's own commands (SimpleShell, Configurator) that change what the Z1 keeps, or play
/// a file outside Run, each with what it does.
const FIRMWARE_COMMANDS: [(&str, &str); 7] = [
    ("rm", "deletes a file on the Z1's storage"),
    ("mv", "renames a file on the Z1's storage"),
    ("config-set", "changes a setting the Z1 stores"),
    ("config-load", "reloads the settings the Z1 stores"),
    ("fset", "changes the Z1's factory settings"),
    ("dfu", "puts the Z1 into firmware update mode"),
    ("play", "plays a file on the Z1 outside Run"),
];

/// The firmware command a line holds, as the shell reads its first word, with what it does;
/// None for NC.
fn firmware_command(program: &ProgramLines, index: usize) -> Option<(&'static str, &'static str)> {
    if program.blocks.get(index)?.problem != Some(NcBlockProblem::Syntax) {
        return None;
    }
    let line = program.lines.get(index)?;
    let name = trim_space(line).split(is_space).next().unwrap_or_default().to_lowercase();
    FIRMWARE_COMMANDS.iter().find(|(command, _)| *command == name).copied()
}

/// The lines that hold a firmware command.
fn firmware_command_lines(program: &ProgramLines) -> Vec<u64> {
    (0..program.lines.len())
        .filter(|index| firmware_command(program, *index).is_some())
        .map(|index| index as u64 + 1)
        .collect()
}

fn firmware_commands() -> StageRule<ProgramStage> {
    StageRule::<ProgramStage>::error(
        "firmware-commands",
        "Firmware Commands (rm, config-set, play)",
        "The Z1's own commands that delete or rename files on its storage, change its settings or factory settings, start firmware update mode or play a file outside Run.",
        |subject, _| firmware_command_lines(&subject.program).is_empty(),
        |failure| {
            let program = &failure.first.program;
            let command = (0..program.lines.len()).find_map(|index| firmware_command(program, index));
            let (name, does) = command.unwrap_or_default();
            RuleText::problem(format!("{name} {does}."))
        },
    )
    .locate(|subject| firmware_command_lines(&subject.program))
    .fixes(RuleFixes {
        offer: |failure| {
            vec![ProgramFix {
                resolution: RuleFixResolution::Drop,
                label: if failure.count == 1 { "Remove the Command" } else { "Remove the Commands" }
                    .to_owned(),
                description: "Nothing the machine cuts changes.".to_owned(),
            }]
        },
        // Lines keep their numbers: a command's line is left empty.
        apply: Some(|subject, _| {
            let program = &subject.program;
            let lines: Vec<String> = program
                .lines
                .iter()
                .enumerate()
                .map(|(index, line)| {
                    if firmware_command(program, index).is_none() { line.clone() } else { String::new() }
                })
                .collect();
            with_lines(subject, &lines)
        }),
    })
}

/// The Z1's program rules: what it does not run as written.
pub fn z1_rules() -> Vec<StageRule<ProgramStage>> {
    vec![
        spindle_reverse(),
        relative_centres(),
        absolute_centres(),
        radius_arcs(),
        mode_cancels(),
        tool_length_offsets(),
        cutter_compensation(),
        erases_stored_data(),
        firmware_commands(),
    ]
}
