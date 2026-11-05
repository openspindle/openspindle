//! The import wizard: the plan's questions
//! one at a time, "Question 1 of 2" over each, its choices as radio cards, then Previous, Next
//! and Import. Choosing sends the answer at once; which question shows stays in UI memory while
//! the dialog is open.

use egui::{Id, Rect, RichText, Sense, Stroke, StrokeKind, Ui, Vec2, pos2};
use openspindle_present::{ImportChoiceVm, ImportQuestionVm, ImportVm};

use super::{footer, footer_row, header, just_opened};
use crate::theme::{self, over, space, stroke};
use crate::widgets::{self, ButtonVariant, action_button};
use crate::{Intents, ids};

/// A choice's least height.
const CHOICE_HEIGHT: f32 = 44.0;
const RADIO: f32 = widgets::RADIO;
/// A choice's fills and borders: the input colour at 40 % on hover, the primary colour at 10 %
/// as a checked fill and at 40 % as its border.
const HOVER: f32 = 0.4;
const CHECKED_FILL: f32 = 0.1;
const CHECKED_BORDER: f32 = 0.4;
/// Names the question showing.
const MEMORY: &str = "import.question";

/// The question showing, for the plan it belongs to.
#[derive(Clone, Debug, Default)]
struct Memory {
    index: usize,
    /// The plan's title and question count: another plan starts at its first question.
    plan: (String, usize),
}

pub fn show(ui: &mut Ui, vm: &ImportVm, out: &mut Intents) {
    header(ui, &vm.title, None);
    // The import under way, or why it failed, with Cancel; then its questions.
    let Some(questions) = vm.questions.ready() else {
        widgets::load_vm(ui, &vm.questions, out, |_, _, _| ());
        footer(ui, &[&vm.close], ButtonVariant::Outline, out);
        return;
    };
    let id = Id::unique(ids::DIALOG).with(MEMORY);
    let plan = (vm.title.clone(), questions.len());
    let mut memory: Memory = ui.data(|d| d.get_temp(id)).unwrap_or_default();
    if just_opened(ui) || memory.plan != plan {
        memory = Memory { plan, ..Memory::default() };
    }
    let last = questions.len().saturating_sub(1);
    memory.index = memory.index.min(last);

    if let Some(question) = questions.get(memory.index) {
        // The question and the actions, `space::S4` apart.
        ask(ui, question, out);
    }
    if let Some(index) = actions(ui, vm, memory.index, last, out) {
        memory.index = index;
    }
    ui.data_mut(|d| d.insert_temp(id, memory));
}

/// The question's title, an issue's problem and suggestion, and its choices `space::S1_5` apart.
fn ask(ui: &mut Ui, question: &ImportQuestionVm, out: &mut Intents) {
    let t = theme::tokens(ui.ctx());
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = space::S3;
        let title =
            RichText::new(&question.title).font(theme::medium(theme::size::SM)).color(t.popover_foreground);
        ui.label(title);
        // An issue's question: "Problem: …", then "Suggested: …" (`ProblemText`).
        if let Some(problem) = &question.problem {
            let suggestion = question.suggestion.as_deref().unwrap_or_default();
            let job = super::design_rules::problem_text(problem, suggestion, t.muted_foreground);
            ui.add(egui::Label::new(job).wrap());
        }
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = space::S1_5;
            // The plan's choices: a real list.
            for choice in &question.choices {
                ui.push_id(&choice.id, |ui| {
                    let action = &choice.choice.action;
                    let card = widgets::gated_ui(ui, action.availability(), |ui| radio_card(ui, choice));
                    if card.clicked() && !choice.choice.selected && action.enabled() {
                        out.extend(action.commands().cloned());
                    }
                });
            }
        });
    });
}

/// A choice as a card: the radio, its label and the line under it; the whole card is the target.
fn radio_card(ui: &mut Ui, choice: &ImportChoiceVm) -> egui::Response {
    let t = theme::tokens(ui.ctx());
    let width = ui.available_width();
    let text_left = space::S3 + RADIO + space::S2_5;
    let wrap = width - text_left - space::S3;
    let label = ui.painter().layout(
        choice.choice.action.label().to_owned(),
        theme::medium(theme::size::XS),
        t.popover_foreground,
        wrap,
    );
    let description = choice.description.as_ref().map(|text| {
        ui.painter().layout(text.clone(), theme::regular(theme::size::XS), t.muted_foreground, wrap)
    });
    let text_height =
        label.size().y + description.as_ref().map_or(0.0, |galley| space::S0_5 + galley.size().y);
    let height = (text_height + 2.0 * space::S2_5).max(CHOICE_HEIGHT);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());

    let selected = choice.choice.selected;
    let (fill, border) = match (selected, response.hovered()) {
        (true, _) => (over(t.popover, t.primary, CHECKED_FILL), over(t.popover, t.primary, CHECKED_BORDER)),
        (false, true) => (over(t.popover, t.input, HOVER), t.input),
        (false, false) => (t.popover, t.input),
    };
    let painter = ui.painter();
    painter.rect(rect, t.radius.xl, fill, Stroke::new(stroke::BORDER, border), StrokeKind::Inside);

    // One line centres in the card; with a description the radio stays by the label.
    let top = match description {
        Some(_) => rect.top() + space::S2_5,
        None => rect.center().y - label.size().y / 2.0,
    };
    let radio = Rect::from_min_size(
        pos2(rect.left() + space::S3, top + (label.size().y - RADIO) / 2.0),
        Vec2::splat(RADIO),
    );
    widgets::paint_radio(ui, radio.center(), selected);
    let text_at = pos2(rect.left() + text_left, top);
    let label_height = label.size().y;
    painter.galley(text_at, label, t.popover_foreground);
    if let Some(description) = description {
        painter.galley(text_at + Vec2::new(0.0, label_height + space::S0_5), description, t.muted_foreground);
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The actions: Previous at the start (from the second question), Next or Import at
/// the end; the question to show next, when it changes.
fn actions(ui: &mut Ui, vm: &ImportVm, index: usize, last: usize, out: &mut Intents) -> Option<usize> {
    let mut previous = false;
    let next = footer_row(
        ui,
        |ui| previous = index > 0 && widgets::button(ui, vm.previous, ButtonVariant::Outline).clicked(),
        |ui| match index < last {
            true => widgets::button(ui, vm.next, ButtonVariant::Default).clicked().then_some(index + 1),
            false => {
                action_button(ui, &vm.submit, ButtonVariant::Default, out);
                None
            }
        },
    );
    next.or(previous.then(|| index - 1))
}
