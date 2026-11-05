//! The program rules that hold for every machine: what a program needs to
//! stand on its own.

use openspindle_nc::block::NcWord;
use openspindle_rules::{RuleFixes, RuleText};

use crate::diagnostics::RuleFixResolution;
use crate::rules::stages::{ProgramFix, ProgramStage, ProgramSubject, StageRule};
use openspindle_nc::modal_state::{initial_modal_state, next_modal_state};
use openspindle_nc::numbers::{grouped_decimal, number_text};
use openspindle_nc::program_lines::{ProgramLines, code_of, program_lines};

fn starts_spindle(word: &NcWord) -> bool {
    word.letter == 'M' && (word.value == 3.0 || word.value == 4.0)
}

/// The lines that start the spindle while the program has set no speed with S.
fn unset_speed_lines(program: &ProgramLines) -> Vec<u64> {
    let mut lines = vec![];
    let mut state = initial_modal_state();
    for (index, block) in program.blocks.iter().enumerate() {
        state = next_modal_state(&state, block);
        if state.spindle_speed.is_none()
            && block.problem.is_none()
            && block.message.is_none()
            && block.words.iter().any(starts_spindle)
        {
            lines.push(index as u64 + 1);
        }
    }
    lines
}

fn rpm(speed: f64) -> String {
    format!("{} rpm", grouped_decimal(speed))
}

/// A program that starts the spindle before it sets a speed: it counts on the speed set before
/// it, as programs a CAM exports one per operation do after the first. It runs at whatever speed
/// the machine was left at, and does not combine with other operations, which each set their own.
/// Where what runs before it sets a speed, it offers to start at that speed.
fn spindle_speed() -> StageRule<ProgramStage> {
    StageRule::<ProgramStage>::warning(
        "spindle-speed",
        "Spindle Speed Not Set",
        "A program that starts the spindle (M3) before it sets a speed with S runs at the speed set before it, and does not combine with other operations.",
        |subject, _| unset_speed_lines(&subject.program).is_empty(),
        |failure| {
            let ProgramSubject { program, start } = failure.first;
            let code = unset_speed_lines(program)
                .first()
                .and_then(|line| program.blocks.get((*line as usize).saturating_sub(1)))
                .and_then(|block| block.words.iter().find(|word| starts_spindle(word)))
                .map(code_of)
                .unwrap_or_default();
            match start.spindle_speed {
                None => RuleText {
                    problem: format!(
                        "{code} starts the spindle without a speed, so it runs at whatever speed the machine was left at."
                    ),
                    advice: Some(format!("Set the speed with S where {code} starts the spindle.")),
                    worst: None,
                    details: (),
                },
                Some(speed) => RuleText::problem(format!(
                    "{code} starts the spindle without a speed, so it runs at the {} set before it.",
                    rpm(speed)
                )),
            }
        },
    )
    .configurable()
    .locate(|subject| unset_speed_lines(&subject.program))
    .fixes(RuleFixes {
        offer: |failure| match failure.first.start.spindle_speed {
            None => vec![],
            Some(speed) => vec![ProgramFix {
                resolution: RuleFixResolution::Replace,
                label: format!("Start at {}", rpm(speed)),
                description: format!("Set S{} where the spindle starts.", number_text(speed)),
            }],
        },
        apply: Some(|subject, _| {
            let ProgramSubject { program, start } = subject;
            let Some(speed) = start.spindle_speed else { return subject.clone() };
            let lines = unset_speed_lines(program);
            let resolved: Vec<String> = program
                .lines
                .iter()
                .enumerate()
                .map(|(index, line)| {
                    let spindle = lines
                        .binary_search(&(index as u64 + 1))
                        .ok()
                        .and_then(|_| program.blocks.get(index))
                        .and_then(|block| block.words.iter().find(|word| starts_spindle(word)));
                    match spindle {
                        Some(spindle) if line.is_char_boundary(spindle.start.min(line.len())) => {
                            let at = spindle.start.min(line.len());
                            format!("{}S{} {}", &line[..at], number_text(speed), &line[at..])
                        }
                        _ => line.clone(),
                    }
                })
                .collect();
            ProgramSubject { program: program_lines(&resolved.join("\n")), start: start.clone() }
        }),
    })
}

/// The program rules that hold for every machine: what a program needs to stand on its own.
pub fn program_rules() -> Vec<StageRule<ProgramStage>> {
    vec![spindle_speed()]
}
