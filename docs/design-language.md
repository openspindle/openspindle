# OpenSpindle design language

Every change to the UI follows this document: view models in `crates/present`, drawing in `crates/ui`, the viewer in `crates/viewer`. Run the checklist at the end before a change is done. These are the user's rules; none of them is optional.

## 1. Words

- **Domain terms only.** Use the established name from the domain the thing comes from:
  - CAD assembly, as Autodesk Fusion says it: component, joint, joint origin, Rigid / Slider / Revolute, constraints, Coincident, Concentric, Flush, offset, angle.
  - CAM and CNC: setup, operation, toolpath, stock, part, WCS, Part Attach Point, Table Attach Point, tool number, G54 work offset, tool length offset.
  - Workholding: fixture, vise, jaw, clamp, dowel pin.
  - Machine control: homing, alarm, probe, spindle, jog.

  No invented names and no narrating labels. These were rejected: "Placed on a point", "Rests on", "Faces", "Draws", "For", "At", "Of", "Its frame's origin", "Not said", "Nowhere".
- **Title Case.** Labels, panel titles, buttons, menu items, tabs, select options and table headers are Title Case, as Fusion writes them: "Pause Before", "Park After Machining", "Tool Number", "Move Up". Small words stay lowercase unless they come first: a, an, the, and, or, nor, but, of, to, in, on, at, for, by, from, with, as, per, via. Units stay as written (mm, rpm, mm/min). Hints, notices, errors, descriptions, statuses ("Job completed"), empty states ("No models yet"), loading lines ("Reading toolpaths") and agent approval descriptions are sentence case. A name the user or a file gave (a model's, a setup's, a toolpath's) is shown as written; a default name the app gives is Title Case ("Work Origin").
- **Menus and row actions say the verb.** A menu belongs to its row, so its entries say what they do, not to what: "Suppress", "Move Up", "Remove". Never write "Suppress program Setup - Top · 2D Contour9". The full name belongs only where the context is gone: undo labels, a lone icon's tooltip, agent approvals.
- **Empty means a placeholder.**
  - An unset select shows a muted placeholder, such as "Select Tool" or "Select Material".
  - An unset text field shows "Name of …".
  - Never list an "empty" option or show an empty value: None, Nothing, Nowhere, Not said, No tool assigned.
  - Clearing a value is the control's own affordance.
- **No debug text.** None of these are shown:
  - provenance ("Worked out: …", "From Fusion's setup parameter …");
  - API names (`getPartAttachPoint()`) and check results;
  - frame suffixes ("(bed)", "(WCS)");
  - Rust `{:?}` dumps, ids, and counts nobody asked for.
- **No prose.** No paragraph under a field and no muted note that narrates. A hint is one plain sentence in the label's tooltip, and only when it adds a fact.

## 2. Panels (the inspector)

- **One title.** Every panel is a `widgets::inspector_panel`: a title bar with the entity's name at the panel's very top, then its fields, which scroll under it while the title bar stays. The inspector, the model page, an interactive flow's panel and the Material editor all use it. No other header, no badge ("Fixture", "Uncertain", "Comes with the app"), no card that restates the entity.
- **A panel edits only its own entity.**
  - These are actions on the entity's tree row, never panel buttons: add, remove, delete, duplicate, copy, replace, update, view source.
  - Each is a hover action, with the same action in the row's right-click menu.
  - Nothing is replaced in place: a model's mesh is added or removed through its own flow.
- **Fields are horizontal.** The label sits on the left and the control on the right: `widgets::field_row(…, Control::Fill, …)`. Never put a label above its control, and never a `field_set` legend over a single control.
- **X, Y and Z are one field to a row** (`widgets::axis_rows`), the label on the first row, each field led by its axis letter.
- **A number shows its unit.** Every number field with a unit (mm, °, %) shows it at its end, always; its text takes the room the unit leaves.
- **Booleans are checkboxes** (`widgets::check_field`), one line high, with the box at the row's end. A set of flags is one checklist (`widgets::check_list`). Use a switch only for a genuine on/off state: the vacuum, the work light, a setting being on.
- **A read-only value** is a read-only row (`widgets::xyz_row`), not a disabled input with a refusal tooltip. A setting another program configures, which this app may later let you change (an operation's Feed & Speed from Autodesk Fusion), is a disabled field with its unit, its tooltip saying where to change it.
- **Nothing twice.** A value shown on the tree row isn't repeated in the panel unless the panel is where it's edited.

## 3. Spacing and size

- Spacing comes from `theme::space`.
  - In a panel, fields are `widgets::FIELD_GAP` (S3) apart and groups are `widgets::GROUP_GAP` (S4) apart.
  - A panel's title bar (`widgets::title_bar`) is one control high (`CONTROL_HEIGHT`), its title centred on that height and inset the panel's padding (`widgets::PANEL_PADDING`, S4). It sits right under the rule above the panel, with no band above it.
  - Under the title bar the gap is S2; the fields are padded S4 at the sides and foot. `inspector_panel` keeps both itself.
- **Row heights:**
  - a control is `CONTROL_HEIGHT` tall;
  - a checkbox row, a read-only row and a tree row are one line, `line::ROW`;
  - never pad a small control to a control's height.
- Nothing overflows its panel. A label longer than the label column takes the room the row has (with fixed-width controls). It never overlaps its control.

## 4. Trees and icons

- **One icon per kind of entity, everywhere:**
  - every model is the same model icon, whatever its category (machine, fixture, stock, part) or where it appears;
  - every operation is the operation icon;
  - every toolpath is the toolpath icon.

  The category is a property of the model, shown in its panel. It never changes the icon.
- **One shape per row.** A row's icon, name and form come from what the entity is, never from transient state such as compiling, loading, pending or a toolpath being ready. Something loading shows a loading indicator in place; its icon and name stay the same.
- **A tool is drawn whole.** Its glyph shows the cutting part, the shoulder and the shank to scale, with the cutting part in the tool's colour. It is never just the tip.
- A row's tooltip is its name. Never put frames or coordinates in words there. A row has no count badge unless the count is the point: Setups 3, Operations 7.
- Add goes at the group row's end (+). Row actions show on hover and repeat in the right-click menu.

## 5. The 3D view

- Lines are brightened by colour, never by width. A toolpath line is 1 px on a Retina display.
- No animation in the view: no pulsing, no marching ants, no fades.
- **One toolpath at a time:**
  - in Prepare, the selected operation's, and nothing when none is selected;
  - an interactive flow's preview;
  - the Job page's program.

  Toolpaths are drawn simplified (`ToolpathData::drawn`), and nothing hidden stays in the scene.
- Selection dims the others. There is no outline on the selected model.
- The grid spans the outer bounds of all models, out to the next 10 mm line past them.
- A turn (orbit) pivots on what is in the middle of the view.

## 6. Loading

- An action that opens a dialog opens it at once, with the dialog's loading view inside.
- A blocking operation shows its loading view where its result will appear. A non-blocking one shows a small indicator on what it concerns: a button's spinner, or an indicator on its row.
- A button takes its pending or disabled state from its action (`ActionVm` availability). No caller wires a spinner by hand.

## 7. Code

- **One component per job.** A job the app does in more than one place (a dialog, a list row, a tile, a tree row, a select, a field row, an X/Y/Z group, a table, an empty state, a notice, a badge, a toolbar, a menu, a readout, a swatch) has exactly one widget in `crates/ui/src/widgets` and one view model shape in `crates/present/src/vm`. The same kind of entity shows the same panel wherever it appears: one model panel for every model and model use, one point panel for every point. Before writing UI, find the component that does the job and use it, with its title, labels and behaviour. Never draw a variant for one screen. If the component cannot do what the screen needs, change the component for every screen.
- **Components.** Each job's widget and the view model it takes (`widget(ui, id, &Vm, out)`):
  - a panel: `widgets::inspector_panel` with its `widgets::title_bar`; a model's panel: `widgets::model_panel` (`ModelPanelVm`);
  - a field row: `widgets::field_vm` (`FieldVm`, `FieldKindVm`), its group `widgets::field_group` (`FieldGroupVm`); a number sent with a button: `widgets::number_submit` (`NumberFieldVm`, `SubmitVm`);
  - X, Y and Z: `widgets::axes_field` (`AxesFieldVm`) to edit, `widgets::xyz_row` (`XyzRowVm`) to show, `widgets::readout_tile` (`ReadoutVm`) for a DRO;
  - a select: `widgets::select_field` (`SelectFieldVm`), or `widgets::select_sized` for a choice a form keeps until its `SubmitVm`; a boolean: `widgets::check_field` (`ToggleVm`), a set of them `widgets::check_list` (`CheckListVm`);
  - a list row: `widgets::item_row` (`ItemRowVm`); a tree: `widgets::tree` (`TreeVm` of `TreeNodeVm`s, their menus `MenuEntryVm`); a table: `widgets::table` (`TableVm`); a program listing: `widgets::code_listing` (`CodeListingVm`);
  - a tile to choose: `widgets::choice_tile` in `widgets::tile_grid` (`TileVm`); a card that leads somewhere: `widgets::media_card`; what stands before a title: `widgets::paint_media` (`MediaVm`), swatches included;
  - a header: `dialogs::header_vm`, `widgets::card_header` or `widgets::section_header` (`HeaderVm`), `widgets::card_header_with` for the camera card's;
  - a menu: `widgets::menu_entries` and `widgets::action_menu_button` (`MenuEntryVm`);
  - a button: `widgets::action_button`, `widgets::action_icon_button` or `widgets::action_icon` (`ActionVm`); a toolbar: `widgets::toolbar_frame`, its icon buttons `widgets::action_icon`; tabs: `widgets::action_tabs` (`ToggleGroupVm`);
  - an alert: `widgets::alert_vm` (`AlertVm`); an issue: `widgets::issue_line` (`IssueVm`); a status: `widgets::status_text` (`StatusLineVm`), after a title `StatusVm`; a badge or count: `widgets::badge_vm` (`BadgeVm`);
  - an empty state: `widgets::empty_vm` (`EmptyVm`); loading: `widgets::loading`, `widgets::busy`, `widgets::load_vm` (`LoadingVm`, `LoadVm`); progress: `widgets::progress_vm` (`ProgressVm`);
  - a readout: `widgets::reading`, `widgets::facts` (`ReadingVm`); a sentence with values: `widgets::rich_text` (`TextRun`).

  Sizes, gaps, widths and colours come from `theme` (`space`, `width`, `media`, `line`, `size`, the tokens), never a literal in a screen.
- **Grounded types.** Every concept has one representation, in its domain's crate. No parallel models and no redundant fields: `Node.origin` duplicated `Relation::Placed.by` and was deleted. No per-caller helper where a generic one exists.
- **Layers.**
  - Domain logic stays in domain, wording in present, drawing in ui.
  - Fusion knowledge stays in the Fusion import, and Z1 knowledge in `machines/makera_z1`.
- **No hacks:**
  - no heuristics or guessing (fit-by-size, hidden constants, shifts);
  - no backward compatibility, shims, migrations or aliases: a format change bumps the version and refuses old files;
  - no tests: `cargo xtask ci` is the only check.

## Checklist before a UI change is done

1. Is every label a grounded term, in Title Case, saying what it is and no more?
2. Is every panel an `inspector_panel`, its title bar at the top, with no badge, card or header?
3. Does the panel edit only its own entity? Are add, remove and replace on the row and in its menu?
4. Is every field horizontal? Are booleans one-line checkboxes? Do empty values show placeholders? Does every number show its unit?
5. Is there any prose, debug text, provenance, id, dump or count left? Delete it.
6. Do menu entries say only the verb?
7. Is the icon the same for every entity of a kind? Does any row change its icon, name or form with state? Neither may happen.
8. Does every part of the change use the existing component for its job (§7), with no screen-specific variant?
9. Did you look? Run the drive example on the second display, and check the screenshot against this list.
