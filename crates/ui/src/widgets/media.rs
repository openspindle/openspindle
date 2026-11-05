//! What stands before a title (`MediaVm`): a row's, a tile's, a card's, a header's. One painter
//! draws every kind on the muted ground pictures stand on, so an icon, a picture, a swatch, a tool
//! and a model look the same wherever they are shown.

use egui::{Color32, CornerRadius, Painter, Rect, Vec2};
use openspindle_present::{IconId, MediaVm, ModelPictureVm, ToolPictureVm};

use super::lucide::paint_lucide;
use super::tool_picture::{ToolFrame, paint_tool};
use super::{paint_image, paint_image_cover, paint_material_swatch};
use crate::theme::{self, icon, space};
use crate::viewport::picture::{self, Corners};

/// How a media box is drawn: its corners, the colour behind it (what a scene's rounded corners are
/// covered in: its row's, card's or dialog's ground) and how much of a tool it shows.
#[derive(Clone, Copy, Debug)]
pub struct MediaLook {
    pub radius: CornerRadius,
    pub behind: Color32,
    pub tool: ToolFrame,
}

impl MediaLook {
    /// A box with the theme's medium corners on `behind`, a tool shown by its cutting end.
    pub fn new(ctx: &egui::Context, behind: Color32) -> Self {
        Self { radius: CornerRadius::from(theme::tokens(ctx).radius.md), behind, tool: ToolFrame::Cutting }
    }

    /// The same look, its corners `radius`.
    pub fn with_radius(mut self, radius: impl Into<CornerRadius>) -> Self {
        self.radius = radius.into();
        self
    }

    /// The same look, a tool shown as `tool`.
    pub fn with_tool(mut self, tool: ToolFrame) -> Self {
        self.tool = tool;
        self
    }
}

/// Paints `media` in `rect`.
pub fn paint_media(painter: &Painter, rect: Rect, media: &MediaVm, look: MediaLook) {
    let t = theme::tokens(painter.ctx());
    match media {
        MediaVm::Icon(id) => {
            painter.rect_filled(rect, look.radius, t.muted);
            paint_icon(painter, rect, *id, t.foreground);
        }
        MediaVm::Image(image) => {
            painter.rect_filled(rect, look.radius, t.muted);
            paint_image(painter, rect, image);
        }
        MediaVm::Colour(colour) => {
            painter.rect_filled(rect, look.radius, theme::rgb(*colour));
        }
        MediaVm::Material(finish) => {
            painter.rect_filled(rect, look.radius, t.muted);
            paint_material_swatch(painter, rect, finish);
        }
        MediaVm::Tool(tool) => paint_tool_media(painter, rect, tool.as_ref(), look),
        MediaVm::Model(model) => paint_model_picture(painter, rect, model, look),
        MediaVm::Scene { picture, scene } => {
            let corners = Corners { radius: look.radius, behind: look.behind };
            picture::show(painter, rect, scene.as_ref(), picture, corners);
        }
    }
}

/// A tool drawn from its dimensions in `rect`, on the ground of what holds it; a wrench without
/// them. [`paint_media`]'s `Tool` arm, for a caller that holds the picture and would not copy it.
pub fn paint_tool_media(painter: &Painter, rect: Rect, tool: Option<&ToolPictureVm>, look: MediaLook) {
    let t = theme::tokens(painter.ctx());
    match tool {
        Some(picture) => paint_tool(painter, rect, picture, look.tool),
        None => paint_icon(painter, rect, IconId::Wrench, t.foreground),
    }
}

/// A model's picture in `rect`, in the light or the dark theme's look. [`paint_media`]'s `Model`
/// arm, for a caller that holds the picture and would not copy it.
pub fn paint_model_picture(painter: &Painter, rect: Rect, picture: &ModelPictureVm, look: MediaLook) {
    let t = theme::tokens(painter.ctx());
    painter.rect_filled(rect, look.radius, t.muted);
    match picture {
        ModelPictureVm::Icon(id) => paint_icon(painter, rect, *id, t.muted_foreground),
        ModelPictureVm::Waiting => {}
        ModelPictureVm::Ready { light, dark } => {
            let image = match (t.dark, dark) {
                (true, Some(dark)) => dark,
                _ => light,
            };
            paint_image_cover(painter, rect, image, look.radius, theme::IMAGE_TINT);
        }
    }
}

/// The icon in the middle of `rect`: `icon::XXL` in a box with room for it, smaller in a smaller
/// one (`space::S2` clear of its edges, at least `icon::LG`, never larger than the box).
fn paint_icon(painter: &Painter, rect: Rect, id: IconId, colour: Color32) {
    let room = rect.width().min(rect.height());
    let side = (room - 2.0 * space::S2).clamp(icon::LG, icon::XXL).min(room);
    paint_lucide(painter, Rect::from_center_size(rect.center(), Vec2::splat(side)), id, colour);
}
