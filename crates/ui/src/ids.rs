//! The egui ids the UI names. Ids of things in a list are these salted with the thing's domain
//! id (`ui.push_id(&setup.id, …)`), never with its index.

/// Where the theme's tokens live in the context's data.
pub const TOKENS: &str = "theme.tokens";
/// A 3D view; salted with the view's id.
pub const VIEWPORT: &str = "viewport";
/// The view-options bar over a 3D view; salted like the view.
pub const VIEWER_TOOLBAR: &str = "viewer.toolbar";
/// The view cube over a 3D view; salted like the view.
pub const VIEW_CUBE: &str = "viewer.cube";
/// The visual-style menu of the view-options bar; salted like the view.
pub const VISUAL_STYLE_MENU: &str = "viewer.visual_style";
/// The Selection Filters menu of a model's view-options bar; salted like the view.
pub const SELECTION_FILTERS_MENU: &str = "viewer.selection_filters";
/// The Visibility button in a 3D view's corner; salted like the view.
pub const VIEWER_VISIBILITY: &str = "viewer.visibility";
/// The lighting debug panel's light rig (shared by every 3D view), and its button salted with
/// the view.
pub const LIGHTING_PANEL: &str = "viewer.lighting";
/// A numeric field's text while it is edited; salted with the field's id.
pub const NUMERIC_EDIT: &str = "numeric.edit";
/// A select's popup; salted with the select's id.
pub const SELECT: &str = "select";
/// The header bar.
pub const HEADER: &str = "shell.header";
/// Home's scroll area, and its tiles salted with their keys.
pub const HOME: &str = "home.page";
/// A menu of the header's menu row; salted with its title.
pub const MENU: &str = "shell.menu";
/// A page tab; salted with its page.
pub const TAB: &str = "shell.tab";
/// The header's job indicator.
pub const JOB_INDICATOR: &str = "shell.job";
/// The modal dialog on show.
pub const DIALOG: &str = "shell.dialog";
/// The notices' area.
pub const NOTICES: &str = "shell.notices";
/// A resizable side panel; salted with its `PanelId`.
pub const PANEL: &str = "shell.panel";
/// A side panel's drag edge; salted with its `PanelId`.
pub const PANEL_EDGE: &str = "shell.panel.edge";
/// The central area beside the side panels.
pub const CENTRAL: &str = "shell.central";
/// A tree row's open state or button; salted with the row's domain id.
pub const TREE: &str = "prepare.tree";
/// A name being edited; salted with the item's domain id.
pub const RENAME: &str = "prepare.rename";
/// The sidebar's scroll areas.
pub const SIDEBAR: &str = "prepare.sidebar";
/// The Job page's details column.
pub const JOB_DETAILS: &str = "job.details";
/// The G-code listing.
pub const LISTING: &str = "job.listing";
/// The machine console.
pub const CONSOLE: &str = "job.console";
/// The preview's time scrubber.
pub const PREVIEW_SEEK: &str = "job.preview.seek";
/// The Device page's scroll area.
pub const DEVICE: &str = "device.page";
/// The jog speed select.
pub const JOG_SPEED: &str = "device.jog.speed";
/// A jog pad button; salted with its axis and direction, or Home all's.
pub const JOG_BUTTON: &str = "device.jog.button";
/// An axis' set-work field; salted with the axis.
pub const TOUCH_OFF: &str = "device.touchOff";
/// The spindle's target speed field.
pub const SPINDLE_TARGET: &str = "device.spindle.target";
/// An override's field; salted with which override it is.
pub const OVERRIDE: &str = "device.override";
/// The Connect dialog's address fields.
pub const CONNECT_HOST: &str = "connect.host";
pub const CONNECT_PORT: &str = "connect.port";
/// The approvals card and its header badge.
pub const APPROVALS: &str = "shell.approvals";
pub const AGENTS: &str = "shell.agents";
/// The Simulator card's speed select.
pub const SIMULATOR_SPEED: &str = "device.simulator.speed";
/// The Accessories card's fields: a work light preference (salted with its field), the vacuum's
/// power (salted with its connection) and the camera's video size.
pub const WORK_LIGHT_FIELD: &str = "device.accessories.workLight";
pub const VACUUM_POWER: &str = "device.accessories.vacuumPower";
pub const VIDEO_SIZE: &str = "device.accessories.videoSize";
/// The Anchors card's fields; salted with the anchor's id and the axis.
pub const ANCHOR_FIELDS: &str = "device.anchors";
/// The Anchors card's anchors the user added; salted with what each is for.
pub const ADDED_ANCHORS: &str = "device.addedAnchors";
/// The camera: the window's fullscreen the camera made, a view's picture as rendered or uploaded
/// (salted with the view), the fullscreen area, and the Job picture-in-picture.
pub const CAMERA_FULLSCREEN_MADE: &str = "camera.fullscreen.made";
pub const CAMERA_RENDERED: &str = "camera.rendered";
pub const CAMERA_FRAME: &str = "camera.frame";
pub const CAMERA_FULLSCREEN: &str = "camera.fullscreen";
pub const JOB_CAMERA: &str = "job.camera";
/// The overlay while files are dragged over the window.
pub const DROP: &str = "shell.drop";
/// The Settings dialog's page and its scroll area.
pub const SETTINGS: &str = "shell.settings";
/// An interactive flow's step panel over the Prepare view; salted with the flow's id.
pub const FLOW_PANEL: &str = "prepare.flow.panel";
/// The probing strategies' pictures drawn offscreen.
pub const STRATEGY_PICTURES: &str = "strategy_picture.pictures";
