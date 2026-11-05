//! The 3D views: the scene, the camera, the live overlay, the view-options bar and the pick
//! table.

use std::sync::Arc;

use openspindle_app::{
    AppState, Command, DocumentSubject, FitBox, Flow, PrepareCmd, SelectionFilter, ShellCmd, ViewCmd,
    ViewportId,
};
use openspindle_ports::composition::Frame3;
use openspindle_ports::host::LogLevel;
use openspindle_ports::{BoundingBox, Edit};
use openspindle_scene::{
    CurrentMove, LiveOverlay, PickId, Playback, Preset, Projection, Scene, Touch, Vec3, VisualStyle,
};

use super::action;
use crate::IconId;
use crate::scene_build::{SceneMemo, ScenePick, ScenePicks, live, machine_tool};
use crate::vm::{
    BodyOwner, BodyVm, ChoiceActionVm, LookVm, MenuEntryVm, PickEntryVm, PickTable, STRAIGHT, SelectKinds,
    SelectionVm, ToggleVm, TurnsVm, ViewerToolbarVm, ViewportVm, fit, quarter_turns,
};

/// The pick table, and the scene's picks it was made from (held, so its address identifies it).
#[derive(Default)]
pub(super) struct PicksMemo(Option<(Arc<ScenePicks>, SelectionFilter, usize, Arc<PickTable>)>);

impl PicksMemo {
    /// The table of `picks` as `filter` lets a click select, with the bodies `state`'s outline
    /// has (by its address).
    fn get(
        &mut self,
        state: &AppState,
        layout: &[crate::scene_build::SetupLayout],
        picks: Arc<ScenePicks>,
        filter: SelectionFilter,
    ) -> Arc<PickTable> {
        let outline = Arc::as_ptr(&state.workspace.outline) as usize;
        if let Some((held, kept, of, table)) = &self.0
            && Arc::ptr_eq(held, &picks)
            && *kept == filter
            && *of == outline
        {
            return Arc::clone(table);
        }
        let table = Arc::new(pick_table(state, layout, &picks, filter));
        self.0 = Some((picks, filter, outline, Arc::clone(&table)));
        table
    }
}

pub(super) fn vm(
    state: &AppState,
    id: ViewportId,
    scene: &Arc<Scene>,
    playback: Option<Playback>,
    memo: &SceneMemo,
    picks: &mut PicksMemo,
) -> ViewportVm {
    let view = &state.view;
    let fit_bounds = memo.bounds().map(fit_box);
    let scene_picks = memo.picks();
    // The project's view is filtered; the Job page's has no filter.
    let filter = match id {
        ViewportId::Document(_) => view.selection_filter,
        ViewportId::Job => SelectionFilter::default(),
    };
    // While an interactive flow is on, the project's view shows the tool where the machine is,
    // and the point picked for it to move to.
    let (tool, touch) = match (id, &state.prepare.flow) {
        (ViewportId::Document(_), Some(flow)) if state.shell.preparing() => {
            let plate = flow.subject.setup();
            (machine_tool(state, memo, plate), flow.picked.and_then(|point| picked(state, memo, flow, point)))
        }
        _ => live(state, scene, memo, playback),
    };
    let live = LiveOverlay {
        playback,
        // The bed is under everything: hovering it neither tints it nor names it.
        hover: view
            .hover
            .as_ref()
            .filter(|(at, target)| {
                let pick = scene_picks.pick(target.pick);
                *at == id
                    && !pick.is_some_and(|pick| scene_picks.is_machine(pick))
                    && pick.is_none_or(|pick| selectable(pick, filter))
            })
            .map(|(_, target)| target.pick),
        highlight: view.highlight.map(|target| target.pick).or_else(|| selected_solid(state, &scene_picks)),
        tool,
        touch,
    };
    let table = picks.get(state, memo.layout(), scene_picks, filter);
    // A purpose's selecting, else plain selection; the Job page's view selects wholes only.
    let selection = match id {
        ViewportId::Document(_) => super::picking::vm(state, memo)
            .unwrap_or_else(|| super::selection::project(state, memo, scene, &table, filter)),
        ViewportId::Job => SelectionVm::select(SelectKinds { whole: true, ..SelectKinds::default() }),
    };
    ViewportVm { selection, ..view_vm(state, id, scene, live, fit_bounds, table) }
}

/// A model's document's view: its model's scene, framing `bounds`, `selected` tinted; what its
/// picks point at, `picks`; what a click selects, `selection`.
pub(super) fn design(
    state: &AppState,
    id: ViewportId,
    scene: &Arc<Scene>,
    bounds: BoundingBox,
    picks: Arc<PickTable>,
    selected: Option<PickId>,
    selection: SelectionVm,
) -> ViewportVm {
    let filter = state.view.selection_filter;
    let live = LiveOverlay {
        playback: None,
        // A model is tinted under the pointer while a click on it may select something.
        hover: state
            .view
            .hover
            .as_ref()
            .filter(|(at, _)| *at == id && (filter.models || filter.faces || filter.edges || filter.vertices))
            .map(|(_, target)| target.pick),
        highlight: selected,
        tool: None,
        touch: None,
    };
    ViewportVm { selection, ..view_vm(state, id, scene, live, Some(fit_box(bounds)), picks) }
}

/// The view `id` of `scene`, with its overlay `live`, framing `fit_bounds` once.
fn view_vm(
    state: &AppState,
    id: ViewportId,
    scene: &Arc<Scene>,
    live: LiveOverlay,
    fit_bounds: Option<FitBox>,
    picks: Arc<PickTable>,
) -> ViewportVm {
    let view = &state.view;
    let viewport = view.viewport(id);
    let camera = viewport.camera;
    ViewportVm {
        id,
        scene: Arc::clone(scene),
        camera,
        look: LookVm { show_rapids: view.show_rapids, style: view.style },
        live,
        toolbar: toolbar(state, id, fit_bounds),
        home: action(
            state,
            "Home View",
            Command::View(ViewCmd::Preset { viewport: id, preset: Preset::Perspective }),
        )
        .with_icon(IconId::House),
        turns: turns(state, id, camera),
        picks,
        pending_fit: fit_bounds.filter(|_| viewport.fit_pending),
        selection: SelectionVm::select(SelectKinds::default()),
        visibility: match id {
            ViewportId::Document(_) => super::visibility::vm(state, &super::visibility::MODEL),
            _ => super::visibility::vm(state, &super::visibility::WORKSPACE),
        },
    }
}

/// The view cube's quarter turns about Z, while the camera looks straight down or up; seen from
/// below, the same turn goes the other way round on the screen.
fn turns(state: &AppState, viewport: ViewportId, camera: openspindle_scene::OrbitCamera) -> Option<TurnsVm> {
    let up = camera.back().z;
    if up.abs() <= STRAIGHT {
        return None;
    }
    let sign = up.signum();
    let turn = |label: &str, icon: IconId, quarters: f32| {
        let mut turned = camera;
        turned.yaw = quarter_turns(camera.yaw, quarters);
        action(state, label, Command::View(ViewCmd::Camera { viewport, camera: turned })).with_icon(icon)
    };
    Some(TurnsVm {
        counterclockwise: turn("Rotate 90° Counterclockwise", IconId::RotateCcw, -sign),
        clockwise: turn("Rotate 90° Clockwise", IconId::RotateCw, sign),
    })
}

/// A flow's picked point (on its setup's bed) as the next touch's glow, lying flat.
fn picked(state: &AppState, memo: &SceneMemo, flow: &Flow, point: [f64; 3]) -> Option<Touch> {
    let plate = flow.subject.setup();
    let index = state.workspace.outline.setups.iter().position(|item| item.id == *plate)?;
    let offset_x = memo.layout().get(index)?.offset_x();
    let [x, y, z] = point;
    Some(Touch { at: Vec3::new((x + offset_x) as f32, y as f32, z as f32), normal: Vec3::Z })
}

/// Where the Job viewer's playback is: the running job's reported line, else the preview.
pub(super) fn job_playback(state: &AppState, memo: &SceneMemo) -> Option<Playback> {
    let plate = state.workspace.outline.selected.as_ref()?;
    let toolpath = memo.toolpath_index(plate)?;
    let data = state.toolpaths.get(plate).and_then(|slot| slot.ready())?;
    // The scene draws the drawn moves (`ToolpathData::drawn`): the moves made and the one under
    // way as the drawn moves that stand for them.
    let drawn = &data.drawn;
    let index = |moves: usize| u32::try_from(drawn.drawn_of(moves)).unwrap_or(u32::MAX);
    let made = |moves: usize| match moves >= data.len() {
        true => u32::try_from(drawn.len()).unwrap_or(u32::MAX),
        false => index(moves),
    };
    let skipped = openspindle_app::start_line(state)
        .map_or(0, |line| made(data.line.partition_point(|&l| u64::from(l) < line)));
    if let Some(line) = super::job_timeline::followed_line(state) {
        // Only the job this view's Run sent, for the setup and plan it ran, moves the overlay,
        // until the user scrubs away from it.
        let revealed = made(data.line.partition_point(|&l| l <= line));
        return Some(Playback { toolpath, skipped, revealed, current: None, ahead_end: revealed });
    }
    let preview = &state.job.playback;
    let frame = preview.frame.filter(|_| preview.setup.as_ref() == Some(plate))?;
    let at = drawn.drawn_of(frame.move_index as usize);
    let moves = drawn.moves_of(at);
    // How far along the drawn move: the moves of it made, and the share of the one under way.
    let fraction = match moves.len() {
        0 => frame.fraction,
        n => ((frame.move_index as usize - moves.start) as f32 + frame.fraction) / n as f32,
    };
    let current = u32::try_from(at).unwrap_or(u32::MAX);
    Some(Playback {
        toolpath,
        skipped,
        revealed: made(frame.revealed as usize),
        current: Some(CurrentMove { index: current, fraction }),
        ahead_end: current,
    })
}

/// The pick id of the stock, part or fixture selected in the setup tree, which the viewer tints.
fn selected_solid(state: &AppState, picks: &ScenePicks) -> Option<PickId> {
    state.prepare.selection.iter().find_map(|item| picks.id(&ScenePick::of_item(item)?))
}

fn fit_box(bounds: BoundingBox) -> FitBox {
    FitBox { min: bounds.min.map(|v| v as f32), max: bounds.max.map(|v| v as f32) }
}

fn toolbar(state: &AppState, viewport: ViewportId, bounds: Option<FitBox>) -> ViewerToolbarVm {
    let style_icon = match state.view.style {
        VisualStyle::Smooth => IconId::Cylinder,
        VisualStyle::Edges => IconId::Cuboid,
    };
    ViewerToolbarVm {
        zoom_in: action(state, "Zoom In", Command::View(ViewCmd::Zoom { viewport, step: 1 })),
        zoom_out: action(state, "Zoom Out", Command::View(ViewCmd::Zoom { viewport, step: -1 })),
        fit: action(state, "Zoom to Fit", fit(viewport, bounds)),
        style_icon,
        style_title: "Visual Style",
        style_menu: style_menu(state, viewport),
        selection_title: "Selection Filters",
        selection_filters: matches!(viewport, ViewportId::Document(_))
            .then(|| selection_filters(state, viewport)),
        debug: matches!(state.prefs.diagnostics.log_level, LogLevel::Debug | LogLevel::Trace),
    }
}

/// The Selection Filters menu of a document's view: every kind a click there may select, each
/// checked while it may: models and their faces, edges and vertices, and in the project's view
/// toolpaths and diagnostics too.
fn selection_filters(state: &AppState, viewport: ViewportId) -> Vec<MenuEntryVm> {
    let filter = state.view.selection_filter;
    let entry = |label: &str, on: bool, next: SelectionFilter| {
        MenuEntryVm::toggle(ToggleVm {
            hint: None,
            label: label.to_owned(),
            on: Some(on),
            action: action(state, label, Command::View(ViewCmd::SelectionFilter(next))),
        })
    };
    let mut entries = vec![
        entry("Models", filter.models, SelectionFilter { models: !filter.models, ..filter }),
        entry("Faces", filter.faces, SelectionFilter { faces: !filter.faces, ..filter }),
        entry("Edges", filter.edges, SelectionFilter { edges: !filter.edges, ..filter }),
        entry("Vertices", filter.vertices, SelectionFilter { vertices: !filter.vertices, ..filter }),
    ];
    let in_project = matches!(
        viewport,
        ViewportId::Document(id) if state.shell.document(id).is_some_and(|d| d.subject == DocumentSubject::Project)
    );
    if in_project {
        entries.extend([
            entry("Toolpaths", filter.toolpaths, SelectionFilter { toolpaths: !filter.toolpaths, ..filter }),
            entry(
                "Diagnostics",
                filter.diagnostics,
                SelectionFilter { diagnostics: !filter.diagnostics, ..filter },
            ),
        ]);
    }
    entries
}

/// The visual-style menu: the styles, whether rapids show, and how the view projects.
fn style_menu(state: &AppState, viewport: ViewportId) -> Vec<MenuEntryVm> {
    let style = |style: VisualStyle, label: &str| MenuEntryVm::Choice {
        choice: ChoiceActionVm {
            selected: state.view.style == style,
            action: action(state, label, Command::View(ViewCmd::VisualStyle(style))),
        },
        shortcut: None,
    };
    let projection = |projection: Projection, label: &str| MenuEntryVm::Choice {
        choice: ChoiceActionVm {
            selected: state.view.projection == projection,
            action: action(state, label, Command::View(ViewCmd::Projection(projection))),
        },
        shortcut: None,
    };
    let mut entries = vec![
        MenuEntryVm::Label("Visual Style".to_owned()),
        style(VisualStyle::Smooth, "Shaded"),
        style(VisualStyle::Edges, "Shaded with Visible Edges Only"),
    ];
    // A model's view draws no toolpath.
    if !matches!(viewport, ViewportId::Document(_)) {
        let rapids = state.view.show_rapids;
        entries.push(MenuEntryVm::toggle(ToggleVm {
            hint: None,
            label: "Show Rapids".to_owned(),
            on: Some(rapids),
            action: action(state, "Show Rapids", Command::View(ViewCmd::ShowRapids(!rapids))),
        }));
    }
    entries.extend([
        MenuEntryVm::Separator,
        MenuEntryVm::Label("Camera".to_owned()),
        projection(Projection::Orthographic, "Orthographic"),
        projection(Projection::Perspective, "Perspective"),
        projection(Projection::PerspectiveOrthoFaces, "Perspective with Ortho Faces"),
    ]);
    entries
}

/// Whether the filter lets a click select what `pick` is of.
fn selectable(pick: &ScenePick, filter: SelectionFilter) -> bool {
    match pick {
        ScenePick::Node { .. } => filter.models,
        ScenePick::Toolpath { .. } => filter.toolpaths,
        ScenePick::Flag { .. } => filter.diagnostics,
    }
}

/// What the scene's picks point at: a click on one whole selects its setup, a click on a flag
/// also shows the results card, as the filter lets it (a kind it turns off is no entry, a model
/// one a click selects only its faces, edges and vertices of); a node's body is its faces',
/// edges' and vertices'. The bed is under everything: a click selects it never whole. A click
/// on nothing drops the face, edge or vertex selected.
fn pick_table(
    state: &AppState,
    layout: &[crate::scene_build::SetupLayout],
    picks: &ScenePicks,
    filter: SelectionFilter,
) -> PickTable {
    let outline = &state.workspace.outline;
    // Where a setup's node is in the scene: in its setup's place there.
    let frame = |setup: &openspindle_ports::SetupId, world: Frame3| {
        let index = outline.setups.iter().position(|plate| plate.id == *setup)?;
        Some(layout.get(index)?.root.compose(&world))
    };
    let entities = filter.faces || filter.edges || filter.vertices;
    let entries = picks
        .iter()
        .filter(|(_, scene)| match scene {
            ScenePick::Node { .. } => filter.models || entities,
            _ => selectable(scene, filter),
        })
        .map(|(pick, scene)| {
            let select = Command::Edit(Edit::SelectSetup(Some(scene.setup().clone())));
            let none = Command::Prepare(PrepareCmd::SelectEntity(None));
            let whole = filter.models && !picks.is_machine(scene);
            let click = match scene {
                ScenePick::Flag { .. } => vec![
                    select,
                    none,
                    Command::Prepare(PrepareCmd::DesignRules(true)),
                    Command::Shell(ShellCmd::OpenDocument(DocumentSubject::Project)),
                ],
                ScenePick::Node { .. } if !whole => Vec::new(),
                ScenePick::Node { .. } | ScenePick::Toolpath { .. } => vec![select, none],
            };
            let body = match scene {
                ScenePick::Node { setup, node } => outline.setup(setup).and_then(|plate| {
                    let held = plate.assembly.root.as_ref()?.find(node)?;
                    Some(BodyVm {
                        geometry: held.body.clone()?,
                        frame: frame(setup, held.world?)?,
                        owner: BodyOwner::Setup { setup: setup.clone(), node: node.clone() },
                    })
                }),
                _ => None,
            };
            PickEntryVm { pick, target: Some(scene.clone()), click, body }
        })
        .collect();
    PickTable { entries, miss: vec![Command::Prepare(PrepareCmd::SelectEntity(None))] }
}
