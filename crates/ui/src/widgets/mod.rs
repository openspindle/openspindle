//! The UI's controls, coloured from the theme's tokens. A control returns what the user did (its
//! `Response`, or the value they chose); it never changes app state itself.

mod action;
mod alert;
mod alert_list;
mod axis;
mod badge;
mod button;
mod card;
mod drop_zone;
mod empty;
mod field;
mod form;
mod height_grid;
mod hint;
mod image;
mod install;
mod issue;
mod item;
mod list;
mod listing;
mod loading;
mod lucide;
mod marker;
mod material;
mod measurement;
mod media;
mod media_card;
mod menu;
mod model_card;
mod model_panel;
mod numeric;
mod panel;
mod point_panel;
mod popover;
mod program_rows;
mod progress;
mod radio;
mod reading;
mod row;
mod search;
mod select;
mod submit;
mod table;
mod tabs;
mod text;
mod tile;
mod toggle_group;
mod tool_card;
mod tool_picture;
mod toolbar_button;
mod tree;

pub use action::{
    MenuTrigger, action_button, action_button_below, action_button_sized, action_icon, action_icon_button,
    action_icon_sized, action_menu_button, action_menu_item, action_select, action_select_in, action_tabs,
    action_toggle_group, badge_vm, badge_vm_at, check_field, check_list, check_row, disclosure, gated_ui,
    job_status, paint_count_vm, reason_tooltip, toggle_inline, toggle_menu_item, toggle_row, toolbar_frame,
};
pub use alert::{AlertVariant, alert, alert_vm};
pub use alert_list::alert_bullets;
pub use axis::{AxesLayout, axes_field, axis_label, axis_letter, xyz_galley, xyz_row};
pub use badge::{BadgeVariant, badge, badge_size, count_size};
pub use button::{
    ButtonLead, ButtonLook, ButtonSize, ButtonVariant, OVERLAY_ROUND, button, button_width, button_with,
    icon_button, icon_button_look, paint_button_frame,
};
pub use card::{
    CardSize, card, card_frame, card_header, card_header_with, card_title, frame_room, overlay_card,
    overlay_frame, section_header, surface,
};
pub use drop_zone::drop_zone;
pub use empty::empty_vm;
pub use field::{
    Control, field_group, field_groups, field_label, field_row, field_row_of, field_set, field_vm,
    label_column, legend,
};
pub use form::{
    checkbox_row, commit_text, number_entry, number_field, readonly_field_or, text_area, text_input,
};
pub use height_grid::height_grid;
pub use hint::{hint_label, hint_tooltip};
pub use image::{paint_image, paint_image_cover};
pub use install::install_row;
pub use issue::issue_line;
pub use listing::code_listing;
pub use row::item_row;
pub use tile::{choice_tile, kept_tile, tile_grid};

pub use list::sidebar_item;
pub use loading::{busy, load_vm, loading};
pub use lucide::{lucide, paint_lucide, paint_spinner};
pub use marker::{marker_dot, marker_ring, marker_size};
pub use material::paint_material_swatch;
pub use measurement::set_entry_text;
pub use media::{MediaLook, paint_media, paint_model_picture};
pub use media_card::{MediaCard, media_card};
pub use menu::{MenuOutcome, context_menu, menu_at, menu_entries, menu_width};
pub use model_card::model_tiles;
pub use model_panel::model_panel;
pub use numeric::{numeric_text, rich_text};
pub use panel::{FIELD_GAP, GROUP_GAP, PANEL_PADDING, inspector_panel, stack, title_bar};
pub use point_panel::point_panel;
pub use popover::{POPOVER_PADDING, popover, popover_aligned, popover_frame, popover_title};
pub use progress::{TRACK, paint_progress, progress_vm};
pub use radio::{RADIO, paint_radio};
pub use reading::{
    ReadingLayout, ReadoutSize, facts, reading, reading_with, readings, readout_tile, readout_width,
};
pub use search::{search_field, search_text};
pub use select::{SelectLook, select_field, select_sized};
pub use submit::{Submitted, number_submit, number_submit_row, submit_button, submit_icon};
pub use table::{table, value_table, virtual_table};
pub use tabs::page_tab;
pub use text::{
    bullet_list, error_text, muted, muted_relaxed, paint_rule, paint_text_start, section_title, separator,
    separator_vertical, status_text, truncated,
};
pub use toggle_group::{ToggleGroupStyle, toggle_group_width};
pub use tool_card::{tool_card, tool_card_button};
pub use tool_picture::{ToolFrame, paint_tool};
pub use toolbar_button::toolbar_button;
pub use tree::tree;

use egui::{Frame, Label, RectAlign, Response, RichText};

use crate::theme::{self, space, width};

/// Shows `text` beside `response` while it is hovered (enabled or not), in the tooltip's look
/// (the foreground as fill, wrapping at `width::POPOVER`), on the side `align` gives, without
/// delay. A label's hint is
/// [`hint_label`]: the same tooltip after the pointer rests, with an arrow.
pub fn tooltip(response: Response, text: &str, align: RectAlign) -> Response {
    let mut tip = match response.enabled() {
        true => egui::Tooltip::for_enabled(&response),
        false => egui::Tooltip::for_disabled(&response),
    };
    tip.popup = tip.popup.frame(tooltip_frame(&response.ctx)).align(align).align_alternatives(&[]);
    show_tip(tip, &response.ctx, text);
    response
}

/// [`tooltip`] shown whether `response` is hovered or not, as long as it is called.
pub fn open_tooltip(response: &Response, text: &str, align: RectAlign) {
    let mut tip = egui::Tooltip::for_enabled(response);
    tip.popup = tip.popup.frame(tooltip_frame(&response.ctx)).align(align).align_alternatives(&[]).open(true);
    show_tip(tip, &response.ctx, text);
}

/// [`tooltip`] at the pointer.
pub fn tooltip_at_pointer(response: &Response, text: &str) {
    let mut tip = egui::Tooltip::for_enabled(response).at_pointer();
    tip.popup = tip.popup.frame(tooltip_frame(&response.ctx));
    show_tip(tip, &response.ctx, text);
}

/// The tooltip's padding.
const TIP_PADDING: egui::Vec2 = egui::Vec2::new(space::S3, space::S1_5);

/// The tooltip's frame.
pub(crate) fn tooltip_frame(ctx: &egui::Context) -> Frame {
    let t = theme::tokens(ctx);
    Frame::new()
        .fill(t.foreground)
        .corner_radius(t.radius.md)
        .inner_margin(theme::pad_xy(TIP_PADDING.x, TIP_PADDING.y))
}

/// A tooltip's text, wrapping at `width::POPOVER` less its padding.
pub(crate) fn tip_text(ui: &mut egui::Ui, text: &str) {
    let t = theme::tokens(ui.ctx());
    ui.set_max_width(width::POPOVER - 2.0 * TIP_PADDING.x);
    let rich = RichText::new(text).font(theme::regular(theme::size::XS)).color(t.background);
    ui.add(Label::new(rich).wrap());
}

fn show_tip(tip: egui::Tooltip<'_>, _ctx: &egui::Context, text: &str) {
    tip.show(|ui| tip_text(ui, text));
}
