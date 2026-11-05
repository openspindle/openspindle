//! The lighting debug panel: a button at the end of a 3D view's left toolbar (shown while the
//! log level is Debug or Trace) opening sliders for the viewer's light rig in the view's bottom
//! right corner, the key lights outlined in orange where they are while it is open. The values
//! are this session's view state, shared by every 3D view; the offscreen pictures keep the
//! default rig. Display only: nothing here is a command.

use egui::{
    Align, Align2, Context, Id, Layout, Popup, PopupAnchor, PopupCloseBehavior, PopupKind, Rect, RectAlign,
    RichText, Slider, Ui, Vec2,
};
use openspindle_mesh::Rgba;
use openspindle_present::IconId;
use openspindle_scene::{KeyLight, LightRig};

use crate::theme::{OVERLAY_INSET, line, space};
use crate::widgets::{self, ButtonVariant};
use crate::{ids, theme};

/// The panel's outer width.
const WIDTH: f32 = 2.0 * COLUMN + GAP + 2.0 * widgets::POPOVER_PADDING;
/// A column's width (the keys left, the rest right), and the gap between them.
const COLUMN: f32 = 320.0;
const GAP: f32 = space::S4;
/// A row's name column, and the room a slider's value takes after it.
const NAME: f32 = 112.0;
const VALUE: f32 = 64.0;
/// The least the panel is tall.
const MIN_HEIGHT: f32 = 200.0;

/// The "Medium Key" preset: key 1 a smaller softbox a little higher, a stronger reflection, metal as
/// finished; keys 2 and 3 as by default.
fn medium_key() -> LightRig {
    let d = LightRig::default();
    LightRig {
        keys: [
            KeyLight {
                on: true,
                around: -35.0,
                up: 60.0,
                distance: 3.0,
                width: 0.5,
                height: 0.3,
                intensity: 2.2,
                temperature: 5600.0,
            },
            d.keys[1],
            d.keys[2],
        ],
        fill_intensity: 0.8,
        fill_specular: 0.15,
        sky: 0.8,
        ground: 0.3,
        environment: 0.6,
        tone_mapping: true,
        exposure: 1.1,
        metal_roughness: 0.0,
        metal_metallic: 0.0,
    }
}

/// The "Small Sharp Key" preset: key 1 a small, bright softbox high over the scene, a strong
/// reflection, metal a notch smoother; keys 2 and 3 as by default. "Large Soft Key" is the
/// default rig.
fn small_sharp_key() -> LightRig {
    let d = LightRig::default();
    LightRig {
        keys: [
            KeyLight {
                on: true,
                around: -35.0,
                up: 72.0,
                distance: 3.0,
                width: 0.25,
                height: 0.15,
                intensity: 2.4,
                temperature: 5600.0,
            },
            d.keys[1],
            d.keys[2],
        ],
        fill_intensity: 0.75,
        fill_specular: 0.2,
        sky: 0.8,
        ground: 0.3,
        environment: 0.8,
        tone_mapping: true,
        exposure: 1.1,
        metal_roughness: -0.08,
        metal_metallic: 0.0,
    }
}

fn id() -> Id {
    Id::unique(ids::LIGHTING_PANEL)
}

/// The light rig the 3D views draw with this frame.
pub fn rig(ctx: &Context) -> LightRig {
    ctx.data(|d| d.get_temp::<LightRig>(id())).unwrap_or_default()
}

fn set_rig(ctx: &Context, rig: LightRig) {
    ctx.data_mut(|d| d.insert_temp(id(), rig));
}

fn popup_id(view: Id) -> Id {
    id().with(view).with("popup")
}

/// The colour the view `view` outlines the key lights in: while its panel is open.
pub fn outlines(ctx: &Context, view: Id) -> Option<Rgba> {
    Popup::is_id_open(ctx, popup_id(view)).then_some(theme::light_outline())
}

/// The button in the view `view`'s toolbar, pressed while its panel is open in the bottom right
/// corner of `area`, the view's rect. The panel stays open while the view is turned; the button
/// and Escape close it.
pub fn show(ui: &mut Ui, view: Id, area: Rect) {
    let button_id = id().with(view);
    let open = Popup::is_id_open(ui.ctx(), popup_id(view));
    let button = widgets::toolbar_button(ui, button_id, IconId::SlidersHorizontal, "Lighting (debug)", open);
    let before = rig(ui.ctx());
    let mut r = before;
    let corner = area.shrink(OVERLAY_INSET);
    // As tall as the view has room for: with every key on, it scrolls.
    let max_height = (corner.height() - 2.0 * widgets::POPOVER_PADDING).max(MIN_HEIGHT);
    let frame = widgets::popover_frame(&theme::tokens(ui.ctx()));
    Popup::from_toggle_button_response(&button)
        .id(popup_id(view))
        .kind(PopupKind::Popup)
        .close_behavior(PopupCloseBehavior::IgnoreClicks)
        .anchor(PopupAnchor::ParentRect(corner))
        .align(RectAlign { parent: Align2::RIGHT_BOTTOM, child: Align2::RIGHT_BOTTOM })
        .gap(0.0)
        .frame(frame)
        .width(WIDTH)
        .show(|ui| {
            ui.set_width(WIDTH - 2.0 * widgets::POPOVER_PADDING);
            egui::ScrollArea::vertical()
                .max_height(max_height)
                .min_scrolled_height(max_height)
                .show(ui, |ui| panel(ui, &mut r));
            // The popover finds its height over a few frames (it is placed by its last size): ask for
            // them while it still changes.
            let height = ui.min_rect().height();
            let key = button_id.with("height");
            let last = ui.data(|d| d.get_temp::<f32>(key));
            ui.data_mut(|d| d.insert_temp(key, height));
            if last != Some(height) {
                ui.ctx().request_repaint();
            }
        });
    if r != before {
        set_rig(ui.ctx(), r);
    }
}

/// The panel's rows: the keys in the left column; the fill and surroundings, tone mapping, the
/// metal offsets and the presets in the right one.
fn panel(ui: &mut Ui, r: &mut LightRig) {
    ui.spacing_mut().item_spacing = Vec2::new(space::S2, space::S1);
    widgets::popover_title(ui, "Lighting (debug)");
    ui.add_space(space::S1);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        ui.vertical(|ui| {
            ui.set_width(COLUMN);
            let [key_1, key_2, key_3] = &mut r.keys;
            key_section(ui, "Key 1", "The main light, over your left shoulder by default", key_1);
            key_section(ui, "Key 2", "A smaller light from the right-rear by default", key_2);
            key_section(ui, "Key 3", "A rim light from above and behind by default", key_3);
        });
        ui.vertical(|ui| {
            ui.set_width(COLUMN);
            heading(ui, "Fill and Surroundings");
            row(ui, "Fill Intensity", Slider::new(&mut r.fill_intensity, 0.0..=3.0));
            row(ui, "Fill Specular", Slider::new(&mut r.fill_specular, 0.0..=1.0));
            row(ui, "Sky", Slider::new(&mut r.sky, 0.0..=2.0));
            row(ui, "Ground", Slider::new(&mut r.ground, 0.0..=2.0));
            row(ui, "Reflection", Slider::new(&mut r.environment, 0.0..=3.0));
            heading(ui, "Tone Mapping");
            if let Some(on) = widgets::checkbox_row(ui, r.tone_mapping, "PBR Neutral", None, true) {
                r.tone_mapping = on;
            }
            row(ui, "Exposure", Slider::new(&mut r.exposure, 0.25..=3.0));
            heading(ui, "Metal Finishes");
            row(ui, "Roughness +", Slider::new(&mut r.metal_roughness, -0.5..=0.5));
            row(ui, "Metallic +", Slider::new(&mut r.metal_metallic, -0.5..=0.5));
            ui.add_space(space::S1_5);
            ui.horizontal(|ui| {
                if widgets::button(ui, "Large Soft Key", ButtonVariant::Outline).clicked() {
                    *r = LightRig::default();
                }
                if widgets::button(ui, "Medium Key", ButtonVariant::Outline).clicked() {
                    *r = medium_key();
                }
                if widgets::button(ui, "Small Sharp Key", ButtonVariant::Outline).clicked() {
                    *r = small_sharp_key();
                }
            });
            ui.horizontal(|ui| {
                if widgets::button(ui, "Reset", ButtonVariant::Ghost).clicked() {
                    *r = LightRig::default();
                }
                if widgets::button(ui, "Copy Values", ButtonVariant::Secondary).clicked() {
                    ui.ctx().copy_text(literal(r));
                }
            });
        });
    });
}

/// A key light's section: its name (what it is on hover) with its checkbox, then, while it is on,
/// its sliders.
fn key_section(ui: &mut Ui, title: &str, hint: &str, key: &mut KeyLight) {
    ui.add_space(space::S1);
    if let Some(on) = widgets::checkbox_row(ui, key.on, title, Some(hint), true) {
        key.on = on;
    }
    if !key.on {
        return;
    }
    row(ui, "Around (°)", Slider::new(&mut key.around, -180.0..=180.0));
    row(ui, "Up (°)", Slider::new(&mut key.up, -10.0..=120.0));
    row(ui, "Distance (radii)", Slider::new(&mut key.distance, 1.2..=10.0));
    row(ui, "Width (radii)", Slider::new(&mut key.width, 0.0..=2.0));
    row(ui, "Height (radii)", Slider::new(&mut key.height, 0.0..=2.0));
    row(ui, "Intensity", Slider::new(&mut key.intensity, 0.0..=6.0));
    row(ui, "Temperature (K)", Slider::new(&mut key.temperature, 2500.0..=10000.0).step_by(50.0));
}

fn name(text: &str) -> RichText {
    RichText::new(text).font(theme::regular(theme::size::XS))
}

fn heading(ui: &mut Ui, text: &str) {
    ui.add_space(space::S1);
    widgets::section_title(ui, text);
}

/// A row's name, left in its column.
fn row_name(ui: &mut Ui, label: &str) {
    let t = theme::tokens(ui.ctx());
    ui.allocate_ui_with_layout(Vec2::new(NAME, line::ROW), Layout::left_to_right(Align::Center), |ui| {
        ui.set_min_size(Vec2::new(NAME, line::ROW));
        ui.label(name(label).color(t.popover_foreground));
    });
}

/// A slider with its name before it and its value after it.
fn row(ui: &mut Ui, label: &str, slider: Slider<'_>) {
    let t = theme::tokens(ui.ctx());
    ui.horizontal(|ui| {
        row_name(ui, label);
        ui.spacing_mut().slider_width = COLUMN - NAME - ui.spacing().item_spacing.x - VALUE;
        ui.visuals_mut().widgets.inactive.bg_fill = t.input;
        ui.visuals_mut().selection.bg_fill = t.primary;
        ui.add(slider.trailing_fill(true));
    });
}

/// `rig` as the Rust literal the final commit takes.
fn literal(rig: &LightRig) -> String {
    let mut keys = String::new();
    for key in &rig.keys {
        keys.push_str(&format!(
            "        KeyLight {{\n            on: {:?},\n            around: {:?},\n            up: {:?},\n            \
             distance: {:?},\n            width: {:?},\n            height: {:?},\n            intensity: {:?},\n            temperature: {:?},\n        \
             }},\n",
            key.on,
            key.around,
            key.up,
            key.distance,
            key.width,
            key.height,
            key.intensity,
            key.temperature,
        ));
    }
    format!(
        "LightRig {{\n    keys: [\n{keys}    ],\n    fill_intensity: {:?},\n    fill_specular: {:?},\n    sky: {:?},\n    \
         ground: {:?},\n    environment: {:?},\n    tone_mapping: {:?},\n    exposure: {:?},\n    metal_roughness: {:?},\n    \
         metal_metallic: {:?},\n}}\n",
        rig.fill_intensity,
        rig.fill_specular,
        rig.sky,
        rig.ground,
        rig.environment,
        rig.tone_mapping,
        rig.exposure,
        rig.metal_roughness,
        rig.metal_metallic,
    )
}
