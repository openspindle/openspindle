//! Values as numbers: their text with Space Mono digits ("Space Mono Numerals"), and the input
//! every field is drawn with (a control high, on the input's wash and border, its addons at
//! its ends), whose typed text stays in UI memory.

use egui::epaint::text::ByteRangeExt;
use egui::text::{LayoutJob, TextFormat};
use egui::{
    Align, Color32, Id, Key, Margin, Response, RichText, Sense, Shape, Stroke, StrokeKind, TextEdit, Ui, Vec2,
};

use openspindle_present::TextRun;

use crate::ids;
use crate::theme::{self, CONTROL_HEIGHT, line, space, stroke, width};

/// The characters the app draws in its numeral font: `+ , - .` and `/ 0–9 :`, and the minus sign.
fn is_numeral(c: char) -> bool {
    matches!(c, '+'..='.' | '/'..=':' | '\u{2212}')
}

/// Whether the character at `i` of `chars` is part of a number: a digit, or a numeral sign or
/// separator beside one ("−12.5", "1,000", "10:30"); a comma in words ("Aluminium, machined")
/// stays in the text font.
fn in_number(chars: &[char], i: usize) -> bool {
    let digit = |at: Option<usize>| at.and_then(|at| chars.get(at)).is_some_and(char::is_ascii_digit);
    match chars[i] {
        c if c.is_ascii_digit() => true,
        c if is_numeral(c) => digit(i.checked_sub(1)) || digit(Some(i + 1)),
        _ => false,
    }
}

/// `text` at `size` points in `colour`, its numerals in Space Mono and the rest in the text font:
/// how every value is shown.
pub fn numeric_text(text: &str, size: f32, colour: Color32) -> LayoutJob {
    let mut job = LayoutJob::default();
    let mut push = |run: &str, numeral: bool| {
        let font_id = match numeral {
            true => theme::mono(size),
            false => theme::regular(size),
        };
        job.append(
            run,
            0.0,
            TextFormat { font_id, color: colour, valign: Align::Center, ..Default::default() },
        );
    };
    let mut start = 0;
    let mut current: Option<bool> = None;
    let chars: Vec<char> = text.chars().collect();
    for (n, (i, _)) in text.char_indices().enumerate() {
        let numeral = in_number(&chars, n);
        if let Some(run) = current
            && run != numeral
        {
            push(&text[start..i], run);
            start = i;
        }
        current = Some(numeral);
    }
    if let Some(numeral) = current {
        push(&text[start..], numeral);
    }
    job
}

/// Appends `other`'s runs to `job`, the first after `leading` points of space.
pub(super) fn append_job(job: &mut LayoutJob, other: &LayoutJob, leading: f32) {
    let mut leading = leading;
    for section in &other.sections {
        job.append(section.byte_range.slice(&other.text), leading, section.format.clone());
        leading = 0.0;
    }
}

/// A sentence with values (`widgets::rich_text`) in `colour`: plain text, medium text, numbers in
/// the numeric face, and an axis' letter bold in its colour with its value in the
/// numeric face, after a space (`space::S1`) or joined to it as in Z0.
pub fn rich_text(ui: &Ui, runs: &[TextRun], colour: Color32) -> LayoutJob {
    let t = theme::tokens(ui.ctx());
    let mut job = LayoutJob::default();
    let format = |font_id, color| TextFormat {
        font_id,
        color,
        line_height: Some(line::XS_RELAXED),
        valign: Align::Center,
        ..Default::default()
    };
    for run in runs {
        match run {
            TextRun::Text(text) => job.append(text, 0.0, format(theme::regular(theme::size::XS), colour)),
            TextRun::Medium(text) => job.append(text, 0.0, format(theme::medium(theme::size::XS), colour)),
            TextRun::Numeric(text) => {
                let numeric = numeric_text(text, theme::size::XS, colour);
                for section in &numeric.sections {
                    let run = section.byte_range.slice(&numeric.text);
                    job.append(run, 0.0, format(section.format.font_id.clone(), colour));
                }
            }
            TextRun::Axis { axis, value, joined } => {
                let letter = format(theme::medium(theme::size::XS), t.axis(*axis));
                job.append(super::axis::axis_letter(*axis), 0.0, letter);
                let gap = match joined {
                    true => 0.0,
                    false => space::S1,
                };
                job.append(value, gap, format(theme::mono(theme::size::XS), colour));
            }
        }
    }
    job
}

/// The number in `text`, taking the minus sign and a decimal comma too.
pub(super) fn parse(text: &str) -> Option<f64> {
    let normal: String = text
        .trim()
        .chars()
        .map(|c| match c {
            '\u{2212}' => '-',
            ',' => '.',
            other => other,
        })
        .collect();
    normal.parse::<f64>().ok().filter(|v| v.is_finite())
}

pub struct EntryResponse {
    pub response: Response,
    /// The number typed, while it parses.
    pub value: Option<f64>,
    /// Nothing is typed in it.
    pub empty: bool,
    /// Enter was pressed in it this frame.
    pub submitted: bool,
}

/// A field named `id` whose text stays in UI memory between frames, drawn as `look`: what it
/// holds as a number, and whether Enter was pressed in it.
pub(super) fn kept_entry(ui: &mut Ui, id: Id, look: &InputLook<'_>) -> EntryResponse {
    let key = entry_key(id);
    let mut text = ui.data(|d| d.get_temp::<String>(key)).unwrap_or_default();
    let response = input(ui, id, &mut text, look);
    let submitted = response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
    let value = parse(&text);
    let empty = text.trim().is_empty();
    ui.data_mut(|d| d.insert_temp(key, text));
    EntryResponse { response, value, empty, submitted }
}

/// Where the text typed into the entry named `id` is kept.
pub(super) fn entry_key(id: Id) -> Id {
    Id::unique(ids::NUMERIC_EDIT).with(id)
}

/// What an input shows around its text and how it lays the text out : an addon at its start
/// (an axis letter in its colour) and its end (the unit), medium and muted, and its placeholder.
#[derive(Debug, Clone, Copy)]
pub(super) struct InputLook<'a> {
    pub lead: Option<(&'a str, Color32)>,
    pub unit: Option<&'a str>,
    pub placeholder: &'a str,
    /// A number (right-aligned in the numeric face, the placeholder too); else text from the
    /// start.
    pub number: bool,
    /// Its text in the code face (a configuration, a program).
    pub mono: bool,
    /// Several lines, this many rows tall (a text area); else one line, a control high.
    pub rows: Option<usize>,
}

impl<'a> InputLook<'a> {
    /// A number field without addons.
    pub const fn number(placeholder: &'a str) -> Self {
        Self { lead: None, unit: None, placeholder, number: true, mono: false, rows: None }
    }

    /// A text field.
    pub const fn text(placeholder: &'a str) -> Self {
        Self { lead: None, unit: None, placeholder, number: false, mono: false, rows: None }
    }

    /// The same text field in the code face.
    pub const fn code(mut self) -> Self {
        self.mono = true;
        self
    }

    /// The same text field `rows` rows tall.
    pub const fn lines(mut self, rows: usize) -> Self {
        self.rows = Some(rows);
        self
    }
}

/// An input the width of the row (at least [`width::FIELD_MIN`]) and a control high (its rows
/// high for a text area): its box, its addons (`space::S2` from its edges, the text `space::S1_5` from
/// them, `space::S2` without), and the text edit named `id` over `text`. A click on its box or an
/// addon focuses the text. The text edit's response.
pub(super) fn input(ui: &mut Ui, id: Id, text: &mut String, look: &InputLook<'_>) -> Response {
    let t = theme::tokens(ui.ctx());
    let width = ui.available_width().max(width::FIELD_MIN);
    let (height, pad_y) = match look.rows {
        Some(rows) => (rows as f32 * line::XS_RELAXED + 2.0 * space::S1_5, space::S1_5),
        None => (CONTROL_HEIGHT, 0.0),
    };
    let (rect, area) = ui.allocate_exact_size(Vec2::new(width, height), Sense::CLICK);
    let background = ui.painter().add(Shape::Noop);
    let addon = theme::medium(theme::size::XS);
    let mut inner = rect.shrink2(Vec2::new(space::S2, pad_y));
    if let Some((lead, colour)) = look.lead {
        let galley = ui.painter().layout_no_wrap(lead.to_owned(), addon.clone(), colour);
        let at = egui::pos2(inner.left(), rect.center().y - galley.size().y / 2.0);
        inner.set_left(at.x + galley.size().x + space::S1_5);
        ui.painter().galley(at, galley, colour);
    }
    if let Some(unit) = look.unit {
        let galley = ui.painter().layout_no_wrap(unit.to_owned(), addon, t.muted_foreground);
        let at = egui::pos2(inner.right() - galley.size().x, rect.center().y - galley.size().y / 2.0);
        inner.set_right(at.x - space::S1_5);
        ui.painter().galley(at, galley, t.muted_foreground);
    }
    let size = theme::size::XS;
    let (number, mono, multiline) = (look.number, look.mono, look.rows.is_some());
    let face = |size: f32| match mono {
        true => theme::mono(size),
        false => theme::regular(size),
    };
    let mut layouter = |ui: &Ui, buffer: &dyn egui::TextBuffer, wrap: f32| {
        let job = match (number, multiline) {
            (true, _) => numeric_text(buffer.as_str(), size, t.foreground),
            (false, false) => {
                LayoutJob::simple_singleline(buffer.as_str().to_owned(), face(size), t.foreground)
            }
            (false, true) => {
                let mut job = LayoutJob::simple(buffer.as_str().to_owned(), face(size), t.foreground, wrap);
                for section in &mut job.sections {
                    section.format.line_height = Some(line::XS_RELAXED);
                }
                job
            }
        };
        ui.painter().layout_job(job)
    };
    let (align, hint) = match (number, multiline) {
        (true, _) => (
            egui::Align2::RIGHT_CENTER,
            egui::WidgetText::from(numeric_text(look.placeholder, size, t.muted_foreground)),
        ),
        (false, true) => (
            egui::Align2::LEFT_TOP,
            egui::WidgetText::from(
                RichText::new(look.placeholder).font(face(size)).color(t.muted_foreground),
            ),
        ),
        (false, false) => (
            egui::Align2::LEFT_CENTER,
            egui::WidgetText::from(
                RichText::new(look.placeholder).font(face(size)).color(t.muted_foreground),
            ),
        ),
    };
    let edit = match look.rows {
        Some(rows) => TextEdit::multiline(text).desired_rows(rows).lock_focus(true),
        None => TextEdit::singleline(text),
    };
    let edit = edit
        .id(id)
        .frame(egui::Frame::NONE)
        .margin(Margin::ZERO)
        .desired_width(inner.width())
        .align(align)
        .hint_text(hint)
        .layouter(&mut layouter);
    let mut field = ui.new_child(egui::UiBuilder::new().max_rect(inner));
    // A text area scrolls inside its box when its text is longer than its rows.
    let response = match multiline {
        true => {
            egui::ScrollArea::vertical()
                .id_salt(id.with("scroll"))
                .auto_shrink([false, false])
                .show(&mut field, |ui| edit.show(ui).response.response)
                .inner
        }
        false => edit.show(&mut field).response.response,
    };
    if area.clicked() {
        response.request_focus();
    }
    paint_frame(ui, background, rect, response.has_focus());
    response
}

/// How much of the ring colour a focused input's halo shows.
const FOCUS_HALO: f32 = 0.3;

/// The input's box behind its text: the input's border and wash, the ring when focused. A disabled
/// Ui is faded by egui (`disabled_alpha`).
pub(super) fn paint_frame(ui: &Ui, at: egui::layers::ShapeIdx, rect: egui::Rect, focused: bool) {
    let t = theme::tokens(ui.ctx());
    let border = match focused {
        true => t.ring,
        false => t.input,
    };
    let mut shapes = vec![Shape::rect_filled(rect, t.radius.md, t.field_fill())];
    shapes.push(Shape::rect_stroke(
        rect,
        t.radius.md,
        Stroke::new(stroke::BORDER, border),
        StrokeKind::Inside,
    ));
    if focused {
        let ring = Stroke::new(stroke::FOCUS, t.ring.gamma_multiply(FOCUS_HALO));
        shapes.push(Shape::rect_stroke(rect, t.radius.md, ring, StrokeKind::Outside));
    }
    ui.painter().set(at, Shape::Vec(shapes));
}
