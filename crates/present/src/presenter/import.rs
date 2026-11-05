//! The import wizard (P22): the plan's questions with the answers so far.

use openspindle_app::{AppState, Command, ImportCmd, Work};
use openspindle_ports::host::{ImportAnswer, ImportQuestionId};

use super::action;
use super::reason_words::reason_text;
use crate::vm::{ChoiceActionVm, ImportChoiceVm, ImportQuestionVm, ImportVm, LoadVm, LoadingVm};

pub(super) fn dialog(state: &AppState) -> ImportVm {
    let import = &state.import;
    let underway = state.work.get(&Work::Import);
    let verb = "Import";
    let programs: Vec<&str> = import
        .plan
        .iter()
        .flat_map(|plan| &plan.steps)
        .filter(|step| step.skipped.is_none())
        .map(|step| step.file.as_str())
        .collect();
    let title = match programs.as_slice() {
        [] => verb.to_owned(),
        [only] => format!("{verb} {only}"),
        _ => format!("{verb} {} Programs", programs.len()),
    };
    let answer = |question: &ImportQuestionId| {
        import.answers.iter().find(|answer| answer.question == *question).map(|answer| answer.option.as_str())
    };
    let loading = underway.map(|underway| LoadingVm::new(super::reason_words::reason_text(&underway.doing)));
    let questions = || {
        import
            .plan
            .iter()
            .flat_map(|plan| &plan.questions)
            .map(|question| ImportQuestionVm {
                id: question.id.clone(),
                title: question.label.clone(),
                problem: question.problem.clone(),
                suggestion: question.suggestion.clone(),
                choices: question
                    .options
                    .iter()
                    .map(|option| {
                        let choose = Command::Import(ImportCmd::Answer(ImportAnswer {
                            question: question.id.clone(),
                            option: option.id.clone(),
                        }));
                        ImportChoiceVm {
                            id: option.id.clone(),
                            description: option.description.clone(),
                            choice: ChoiceActionVm {
                                selected: answer(&question.id) == Some(option.id.as_str()),
                                action: action(state, option.label.clone(), choose),
                            },
                        }
                    })
                    .collect(),
            })
            .collect()
    };
    let error = import.error.as_ref().map(reason_text);
    ImportVm {
        title,
        questions: LoadVm::of(loading, error.as_deref(), questions),
        previous: "Previous",
        next: "Next",
        submit: action(state, verb, Command::Import(ImportCmd::Apply)),
        close: action(state, "Cancel", Command::Import(ImportCmd::Cancel)),
    }
}
