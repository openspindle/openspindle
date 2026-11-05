//! Screen-space labels over a 3D view: the scene's labels (the X/Y/Z axis letters), placed
//! through the camera's projection and sized as the sprites were, a fixed size in the scene.

use egui::{Align2, Color32, Rect, Ui};
use openspindle_present::ViewportVm;
use openspindle_scene::{LineStyle, Palette, Vec2};

use crate::theme::{self, space, stroke};

/// A letter's height in the scene, mm: the sprite is 6 mm square with its 44 px glyph in a
/// 64 px canvas.
const LETTER_SIZE: f32 = 6.0 * 44.0 / 64.0;
/// Smaller than this, points, a letter is not drawn.
const SMALLEST: f32 = 3.0;
/// A point's name card: its padding, and how far right of the point it starts.
const NAME_PAD: egui::Vec2 = egui::vec2(space::S1_5, space::S0_5);
const NAME_AT: f32 = space::S1;

/// Draws `vm`'s scene's labels over `rect` in `palette`'s colours, but for those under the view
/// cube at `cube` or behind the tool.
pub fn show(ui: &Ui, rect: Rect, cube: Rect, vm: &ViewportVm, palette: &Palette) {
    let labels = &vm.scene.labels;
    if labels.is_empty() || rect.width() < 1.0 || rect.height() < 1.0 {
        return;
    }
    let size = Vec2::new(rect.width(), rect.height());
    let painter = ui.painter_at(rect);
    for label in labels.iter() {
        // As large as the scene has it where it stands (none behind the eye).
        let per_point = vm.camera.world_per_point_at(label.at, size.y);
        if per_point <= 0.0 {
            continue;
        }
        if label.beside {
            let at = vm.camera.project(label.at, size);
            let pos = rect.min + egui::vec2(at.x, at.y);
            if rect.contains(pos) && !cube.contains(pos) {
                name(&painter, pos, &label.text, colour(palette, label.style));
            }
            continue;
        }
        let points = LETTER_SIZE / per_point;
        let at = vm.camera.project(label.at, size);
        let pos = rect.min + egui::vec2(at.x, at.y);
        if points < SMALLEST
            || !rect.contains(pos)
            || cube.expand(points).contains(pos)
            || vm.behind_tool(label.at)
        {
            continue;
        }
        painter.text(
            pos,
            Align2::CENTER_CENTER,
            &*label.text,
            theme::medium(points),
            colour(palette, label.style),
        );
    }
}

/// A point's name starting at `at`, at the sidebar's text size on a small card (the background,
/// a border of the mark's `colour`), so it reads on the bed, the stock and the grid alike.
fn name(painter: &egui::Painter, at: egui::Pos2, text: &str, colour: Color32) {
    let t = theme::tokens(painter.ctx());
    let galley = painter.layout_no_wrap(text.to_owned(), theme::medium(theme::size::XS), t.foreground);
    let card = Rect::from_min_size(
        egui::pos2(at.x + NAME_AT, at.y - galley.size().y / 2.0 - NAME_PAD.y),
        galley.size() + 2.0 * NAME_PAD,
    );
    let border = egui::Stroke::new(stroke::BORDER, colour);
    painter.rect(card, t.radius.sm, t.background, border, egui::StrokeKind::Inside);
    painter.galley(card.min + NAME_PAD, galley, t.foreground);
}

/// A style's colour in the theme's palette.
fn colour(palette: &Palette, style: LineStyle) -> Color32 {
    let c = palette.colour(style);
    Color32::from_rgba_unmultiplied(c.r, c.g, c.b, c.a)
}
