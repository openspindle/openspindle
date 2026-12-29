//! The view cube at the top right of a 3D view, as CAD programs have it: a cube turned as the
//! camera is, its faces named after the machine's sides (the front towards −Y, the top up Z) and
//! the machine's axes at its front left bottom corner. Each face, edge and corner is a region of
//! its own: hovering one lights it, and clicking it looks from there (a face straight on, an edge
//! at 45°, a corner isometric), keeping the target and the zoom. Dragging the cube orbits. The
//! house at the bottom left of the cube's square goes to the home view; looking straight at a
//! face, the triangles beside the cube step to the faces around it, and looking straight down or
//! up, the arrows above the house turn the view 90°. Nothing here changes the camera: it emits the
//! camera it would be.

use egui::emath::GuiRounding as _;
use egui::epaint::{Mesh, Vertex};
use egui::{
    Color32, CursorIcon, Id, Painter, Pos2, Rect, Role, Sense, Shape, Stroke, TextureId, Ui, UiBuilder, Vec2,
    WidgetInfo,
};
use openspindle_ports::Axis;
use openspindle_present::{IconId, STRAIGHT, ViewportVm, cube_name};
use openspindle_scene::{HALF_HEIGHT, Mat4, OrbitCamera, Vec2 as SceneVec2, Vec3};

use super::pick;
use crate::theme::{self, CONTROL_HEIGHT, OVERLAY_INSET, Tokens, over, space, stroke};
use crate::widgets::action_icon;
use crate::{Intents, ids};

/// The side of the square the cube and its axes take, points.
const SQUARE: f32 = 112.0;
/// The gap between the buttons' column and the cube's square, points; the room its
/// axes' letters take outside the square.
const GAP: f32 = space::S2;
/// The widget's size: the buttons in a column, the cube and its axes right of them.
pub const SIZE: Vec2 = Vec2::new(CONTROL_HEIGHT + GAP + SQUARE, SQUARE);
/// How far apart the column's buttons are, from one's middle to the next (the view bar's
/// gap), points.
const BUTTON_STEP: f32 = CONTROL_HEIGHT + space::S1;
/// How far it keeps from the view's edges and from what covers the view.
const INSET: f32 = OVERLAY_INSET;
/// Half the cube's side, points.
const HALF: f32 = 26.0;
/// How far below the square's top the house's middle is: level with the cube's top corner as
/// it mostly turns, points.
const HOUSE_DROP: f32 = SQUARE / 2.0 - HALF * 1.5;
/// Where a face's edge and corner regions start, from its middle (its half side is 1).
const BAND: f32 = 0.6;
/// How far the axes reach from their corner, in half sides (along an edge is 2).
const AXIS: f32 = 2.5;
/// The step triangles: how far their tips are from the cube's middle, and their half width.
const STEP_REACH: f32 = HALF + 15.0;
const STEP_HALF: f32 = 6.0;
/// How far a drag on the cube turns the view: a drag across the square and a button turns it half
/// a turn ([`OrbitCamera::orbit`] turns a full turn across this).
const ORBIT_SPAN: f32 = 2.0 * (CONTROL_HEIGHT + SQUARE);
/// The faces' light, from the top left in the camera's frame (right, up, back), and how much of
/// the muted foreground shades a face lit head on and one turned away; how much of the lit
/// colour a hovered region takes.
const LIGHT: [f32; 3] = [-0.35, 0.55, 0.76];
const SHADE: (f32, f32) = (0.1, 0.25);
const LIT: f32 = 0.55;
/// A face's name: how much of its middle region it may take, the faces' facing (cosine) where it
/// starts and ends fading in, and its strength.
const NAME_FIT: f32 = 1.7;
const NAME_FADE: (f32, f32) = (0.35, 0.2);
const NAME_STRENGTH: f32 = 0.8;
/// The axes' lines, and how far past their ends their letters stand, in half sides.
const AXIS_WIDTH: f32 = 2.0;
const LETTER_PAST: f32 = 0.3;

/// A direction from the cube's middle in whole half sides: a face's (one axis), an edge's (two)
/// or a corner's (three).
type Dir = [i8; 3];

/// A face: its outward normal, its name and the directions its name reads along.
struct Face {
    normal: Dir,
    name: &'static str,
    right: Dir,
    up: Dir,
}

/// The faces, each named and read as it shows looking at it with Z up (the top with the front
/// below it, the bottom with the front above it).
const FACES: [Face; 6] = [
    Face { normal: [0, 0, 1], name: "TOP", right: [1, 0, 0], up: [0, 1, 0] },
    Face { normal: [0, 0, -1], name: "BOTTOM", right: [1, 0, 0], up: [0, -1, 0] },
    Face { normal: [0, -1, 0], name: "FRONT", right: [1, 0, 0], up: [0, 0, 1] },
    Face { normal: [0, 1, 0], name: "BACK", right: [-1, 0, 0], up: [0, 0, 1] },
    Face { normal: [1, 0, 0], name: "RIGHT", right: [0, 1, 0], up: [0, 0, 1] },
    Face { normal: [-1, 0, 0], name: "LEFT", right: [0, -1, 0], up: [0, 0, 1] },
];

/// What the pointer can be over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    /// A face, edge or corner of the cube: the view from there.
    Region(Dir),
    /// The step triangle towards the screen's `side` (0 up, 1 right, 2 down, 3 left), to the
    /// view from `to`.
    Step { side: usize, to: Dir },
}

impl Part {
    fn view(self) -> Dir {
        match self {
            Self::Region(dir) | Self::Step { to: dir, .. } => dir,
        }
    }
}

/// The cube as the camera sees it, scaled into the widget: a miniature of the view, the camera
/// turned and projecting as the view's, looking at the cube's middle in a view the square's size
/// at zoom 1 (in perspective, the eye as far from the cube as the field of view makes it fill
/// the square as it does).
struct Projection {
    middle: Pos2,
    /// World to clip of that camera, the cube's half side [`CUBE_MM`] millimetres.
    view_projection: Mat4,
    right: Vec3,
    up: Vec3,
    back: Vec3,
    /// In perspective, the eye in half sides from the cube's middle.
    eye: Option<Vec3>,
}

/// The cube's half side in the miniature's world: [`HALF`] points at its middle's depth in a
/// view [`SQUARE`] points tall at zoom 1.
const CUBE_MM: f32 = HALF * 2.0 * HALF_HEIGHT / SQUARE;

impl Projection {
    fn new(camera: &OrbitCamera, middle: Pos2) -> Self {
        let mini = OrbitCamera {
            yaw: camera.yaw,
            pitch: camera.pitch,
            projection: camera.projection,
            ..OrbitCamera::default()
        };
        let (right, up) = mini.axes();
        Self {
            middle,
            view_projection: mini.view_projection(SceneVec2::splat(SQUARE)),
            right,
            up,
            back: mini.back(),
            eye: mini.perspective().then(|| (mini.eye() - mini.target) / CUBE_MM),
        }
    }

    /// Where `point` (in half sides from the cube's middle) shows.
    fn at(&self, point: Vec3) -> Pos2 {
        let ndc = self.view_projection.project_point3(point * CUBE_MM);
        self.middle + Vec2::new(ndc.x, -ndc.y) * (SQUARE / 2.0)
    }

    /// How much `dir` points along the view, back at the eye (the cosine).
    fn facing(&self, dir: Vec3) -> f32 {
        dir.normalize_or_zero().dot(self.back)
    }

    /// How much `dir` at `point` (in half sides) points at the eye (the cosine): in perspective,
    /// the way to the eye from there.
    fn facing_from(&self, point: Vec3, dir: Vec3) -> f32 {
        let towards = self.eye.map_or(self.back, |eye| (eye - point).normalize_or_zero());
        dir.normalize_or_zero().dot(towards)
    }

    /// Whether the face whose outward normal is `normal` turns towards the eye.
    fn shows(&self, normal: Vec3) -> bool {
        self.facing_from(normal, normal) > 1e-3
    }
}

/// Where the cube goes over `view`: its top right, clear of what is `covered` there (below each
/// thing, or left of it when there is no room below).
pub fn place(view: Rect, covered: &[Rect]) -> Rect {
    let mut rect = Rect::from_min_size(egui::pos2(view.right() - INSET - SIZE.x, view.top() + INSET), SIZE);
    // Moving clear of one thing can land on another.
    for _ in 0..covered.len() {
        let Some(over) = covered.iter().find(|c| c.intersects(rect)) else { break };
        let below = rect.translate(Vec2::new(0.0, over.bottom() + INSET - rect.top()));
        rect = match below.bottom() <= view.bottom() - INSET {
            true => below,
            false => rect.translate(Vec2::new(over.left() - INSET - rect.right(), 0.0)),
        };
    }
    rect
}

/// Draws the cube of the view `vm` (`id` the view's) in `rect`.
pub fn show(ui: &mut Ui, id: Id, rect: Rect, vm: &ViewportVm, out: &mut Intents) {
    let t = theme::tokens(ui.ctx());
    let id = id.with(ids::VIEW_CUBE);
    let square = Rect::from_min_size(rect.min + Vec2::new(CONTROL_HEIGHT + GAP, 0.0), Vec2::splat(SQUARE));
    let middle = square.center().round_to_pixels(ui.ctx().pixels_per_point());
    let camera = vm.camera;
    let projection = Projection::new(&camera, middle);
    let straight = straight_at(&projection);

    let response = ui.interact(square, id, Sense::click_and_drag());
    let hovered = match response.dragged() {
        true => None,
        false => response.hover_pos().and_then(|at| part_at(&projection, straight, at)),
    };
    // Named for assistive technology by the view the pointer would go to.
    let label = cube_name(hovered.map(|part| part.view()));
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &label));
    if response.dragged_by(egui::PointerButton::Primary) {
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        let d = response.drag_delta();
        if d != Vec2::ZERO && vm.pending_fit.is_none() {
            out.push(vm.orbited(d.x, d.y, ORBIT_SPAN));
        }
    } else if hovered.is_some() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if response.clicked()
        && let Some(part) = response.interact_pointer_pos().and_then(|at| part_at(&projection, straight, at))
    {
        out.push(vm.looking_from(part.view()));
    }

    let painter = ui.painter_at(square.expand(GAP));
    axes(&painter, &t, &projection, false);
    for face in FACES.iter().filter(|face| projection.shows(vec(face.normal))) {
        paint_face(&painter, &t, &projection, face, hovered);
    }
    axes(&painter, &t, &projection, true);
    if let Some(face) = straight {
        steps(&painter, &t, &projection, face, hovered);
    }

    // The house at the square's top-left corner, just outside it, wherever the cube turns, as
    // CAD view cubes have it; looking straight down or up, turning about Z turns the picture on
    // the screen, the turns below it.
    let house =
        egui::pos2(square.left() - GAP, square.top() + HOUSE_DROP) - Vec2::new(CONTROL_HEIGHT, 0.0) / 2.0;
    let slot = |below: f32| {
        let at = Rect::from_center_size(house + Vec2::new(0.0, below), Vec2::splat(CONTROL_HEIGHT));
        UiBuilder::new().max_rect(at)
    };
    ui.scope_builder(slot(0.0), |ui| action_icon(ui, id.with("home"), IconId::House, &vm.home, out));
    if let Some(turns) = &vm.turns {
        ui.scope_builder(slot(2.0 * BUTTON_STEP), |ui| {
            action_icon(ui, id.with("counterclockwise"), IconId::RotateCcw, &turns.counterclockwise, out)
        });
        ui.scope_builder(slot(BUTTON_STEP), |ui| {
            action_icon(ui, id.with("clockwise"), IconId::RotateCw, &turns.clockwise, out)
        });
    }
}

/// The face looked at straight on, if one is.
fn straight_at(projection: &Projection) -> Option<Dir> {
    FACES.iter().map(|face| face.normal).find(|&normal| projection.facing(vec(normal)) > STRAIGHT)
}

/// What is under `at`: a step triangle (while `straight` on a face), else the region of the
/// face in front there.
fn part_at(projection: &Projection, straight: Option<Dir>, at: Pos2) -> Option<Part> {
    if let Some(face) = straight {
        let step = (0..4).map(|side| step(projection, face, side)).find(|(_, corners)| {
            let hit = Rect::from_points(corners).expand(pick::STEP_SLACK);
            hit.contains(at)
        });
        if let Some((part, _)) = step {
            return Some(part);
        }
    }
    FACES
        .iter()
        .filter(|face| projection.shows(vec(face.normal)))
        .flat_map(regions)
        .find(|(_, corners)| contains(&corners.map(|c| projection.at(c)), at))
        .map(|(dir, _)| Part::Region(dir))
}

/// A face's nine regions: the direction each looks from, and its corners on the cube (in half
/// sides from the middle).
fn regions(face: &Face) -> impl Iterator<Item = (Dir, [Vec3; 4])> + '_ {
    let span = |i: i8| match i {
        -1 => (-1.0, -BAND),
        0 => (-BAND, BAND),
        _ => (BAND, 1.0),
    };
    let (normal, right, up) = (vec(face.normal), vec(face.right), vec(face.up));
    (-1..=1).flat_map(move |i| {
        (-1..=1).map(move |j| {
            let ((u0, u1), (v0, v1)) = (span(i), span(j));
            let at = |u: f32, v: f32| normal + right * u + up * v;
            let dir = [0, 1, 2].map(|k| face.normal[k] + face.right[k] * i + face.up[k] * j);
            (dir, [at(u0, v0), at(u1, v0), at(u1, v1), at(u0, v1)])
        })
    })
}

/// Paints a face lit from the top left, `hovered` lit where it lies on the face, and its name.
fn paint_face(painter: &Painter, t: &Tokens, projection: &Projection, face: &Face, hovered: Option<Part>) {
    let normal = vec(face.normal);
    let [right, up, back] = LIGHT;
    let light = (projection.right * right + projection.up * up + projection.back * back).normalize();
    let (lit_head_on, turned_away) = SHADE;
    let fill =
        over(t.card, t.muted_foreground, lit_head_on + turned_away * (1.0 - normal.dot(light).max(0.0)));
    let corners = face_corners(projection, face);
    fill_quad(painter, corners, fill);
    if let Some(Part::Region(lit_dir)) = hovered {
        let lit_fill = over(fill, lit(t), LIT);
        for (_, region) in regions(face).filter(|(dir, _)| *dir == lit_dir) {
            fill_quad(painter, region.map(|c| projection.at(c)), lit_fill);
        }
    }
    // Faces turning edge on fade their names out before the squeezed glyphs blur.
    let (from, over_facing) = NAME_FADE;
    let shown = ((projection.facing_from(normal, normal) - from) / over_facing).clamp(0.0, 1.0);
    if shown > 0.0 {
        name(painter, projection, face, t.foreground.gamma_multiply(NAME_STRENGTH * shown));
    }
    outline(painter, corners, Stroke::new(stroke::BORDER, t.muted_foreground));
}

/// Where `face`'s corners show.
fn face_corners(projection: &Projection, face: &Face) -> [Pos2; 4] {
    let (normal, right, up) = (vec(face.normal), vec(face.right), vec(face.up));
    [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]]
        .map(|[u, v]| projection.at(normal + right * u + up * v))
}

/// Whether the cube's faces in front cover any of `rect`'s corners or its middle.
fn covers(projection: &Projection, rect: Rect) -> bool {
    let points = [rect.left_top(), rect.right_top(), rect.left_bottom(), rect.right_bottom(), rect.center()];
    FACES.iter().filter(|face| projection.shows(vec(face.normal))).any(|face| {
        let corners = face_corners(projection, face);
        points.iter().any(|&point| contains(&corners, point))
    })
}

/// Fills the quad `corners` without the feathered rim a polygon gets: seen almost edge on, a face
/// is a sliver, and its rim's corners would reach far out along it. The outline covers the edges.
fn fill_quad(painter: &Painter, corners: [Pos2; 4], fill: Color32) {
    let mut mesh = Mesh::default();
    for corner in corners {
        mesh.colored_vertex(corner, fill);
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.add(Shape::mesh(mesh));
}

/// Outlines the quad `corners`, each side a line of its own squared off past the corners: a
/// joined outline mitres its corners, and a sliver's mitres reach far out along it.
fn outline(painter: &Painter, corners: [Pos2; 4], stroke: Stroke) {
    for i in 0..4 {
        let (a, b) = (corners[i], corners[(i + 1) % 4]);
        let past = (b - a).normalized() * stroke.width / 2.0;
        painter.line_segment([a - past, b + past], stroke);
    }
}

/// The face's name drawn on it, turned and slanted with it: its glyphs laid out flat, then each
/// vertex put where it lands on the face.
fn name(painter: &Painter, projection: &Projection, face: &Face, colour: Color32) {
    let galley = painter.layout_no_wrap(face.name.to_owned(), theme::medium(theme::size::XXS), colour);
    let size = galley.size();
    // Within the face's middle region, with a margin.
    let fit = (NAME_FIT * HALF / size.x.max(1.0)).min(1.0);
    let [width, height] = painter.ctx().fonts(|f| f.font_image_size());
    let texel = Vec2::new(1.0 / width.max(1) as f32, 1.0 / height.max(1) as f32);
    let normal = vec(face.normal);
    let (right, up) = upright(projection, face);
    let mut mesh = Mesh::with_texture(TextureId::default());
    for row in &galley.rows {
        let visuals = &row.row.visuals;
        let first = u32::try_from(mesh.vertices.len()).unwrap_or(u32::MAX);
        mesh.indices.extend(visuals.mesh.indices.iter().map(|index| index + first));
        mesh.vertices.extend(visuals.mesh.vertices.iter().map(|vertex| {
            let flat = (row.pos + vertex.pos.to_vec2() - size / 2.0).to_vec2() * fit / HALF;
            let color = match vertex.color == Color32::PLACEHOLDER {
                true => colour,
                false => vertex.color,
            };
            Vertex {
                pos: projection.at(normal + right * flat.x - up * flat.y),
                uv: (vertex.uv.to_vec2() * texel).to_pos2(),
                color,
            }
        }));
    }
    painter.add(Shape::mesh(mesh));
}

/// The directions `face`'s name reads along: the top's and the bottom's turned by the quarter
/// turn that reads most upright on the screen (the sides' stand up with Z).
fn upright(projection: &Projection, face: &Face) -> (Vec3, Vec3) {
    let (right, up) = (vec(face.right), vec(face.up));
    if face.normal[2] == 0 {
        return (right, up);
    }
    let turns = [(right, up), (-up, right), (-right, -up), (up, -right)];
    let upright = |(_, up): &(Vec3, Vec3)| up.dot(projection.up);
    turns.into_iter().max_by(|a, b| upright(a).total_cmp(&upright(b))).unwrap_or((right, up))
}

/// What the pointer lights: the primary colour, the bright one over the dark theme's faces.
fn lit(t: &Tokens) -> Color32 {
    match t.dark {
        true => t.sidebar_primary,
        false => t.primary,
    }
}

/// The machine's axes from the cube's front left bottom corner, along its edges and past them,
/// in the axis colours: the parts in `front` of the cube (drawn after it) or behind it (before).
/// A letter behind the cube shows only clear of it: half hidden, it reads as another.
fn axes(painter: &Painter, t: &Tokens, projection: &Projection, front: bool) {
    let origin = Vec3::splat(-1.0);
    for (along, axis) in [(Vec3::X, Axis::X), (Vec3::Y, Axis::Y), (Vec3::Z, Axis::Z)] {
        let colour = t.axis(axis);
        let stroke = Stroke::new(AXIS_WIDTH, colour);
        // Along the edge: seen when a face beside it is (the faces whose normals are the other
        // axes, negated).
        let others = Vec3::ONE - along;
        let edge_seen = [Vec3::X, Vec3::Y, Vec3::Z]
            .into_iter()
            .filter(|other| other.dot(others) > 0.5)
            .any(|other| projection.shows(-other));
        let end = origin + along * 2.0;
        if edge_seen == front {
            painter.line_segment([projection.at(origin), projection.at(end)], stroke);
        }
        // Past the edge: in front when it comes towards the eye.
        if (projection.facing_from(end, along) >= 0.0) == front {
            painter.line_segment([projection.at(end), projection.at(origin + along * AXIS)], stroke);
            let letter = crate::widgets::axis_letter(axis).to_owned();
            let galley = painter.layout_no_wrap(letter, theme::medium(theme::size::XXS), colour);
            let at = projection.at(origin + along * (AXIS + LETTER_PAST));
            let rect = egui::Align2::CENTER_CENTER.anchor_size(at, galley.size());
            if front || !covers(projection, rect) {
                painter.galley(rect.min, galley, colour);
            }
        }
    }
}

/// The triangles beside a face looked at straight on, the one `hovered` lit.
fn steps(painter: &Painter, t: &Tokens, projection: &Projection, face: Dir, hovered: Option<Part>) {
    for side in 0..4 {
        let (part, corners) = step(projection, face, side);
        let fill = match hovered == Some(part) {
            true => lit(t),
            false => t.muted_foreground,
        };
        painter.add(Shape::convex_polygon(corners.to_vec(), fill, Stroke::NONE));
    }
}

/// The step triangle towards the screen's `side` (0 up, 1 right, 2 down, 3 left) beside `face`:
/// what it steps to (the face on that side comes round to the front), and its corners.
fn step(projection: &Projection, face: Dir, side: usize) -> (Part, [Pos2; 3]) {
    let (towards, screen) = match side {
        0 => (projection.up, Vec2::new(0.0, -1.0)),
        1 => (projection.right, Vec2::new(1.0, 0.0)),
        2 => (-projection.up, Vec2::new(0.0, 1.0)),
        _ => (-projection.right, Vec2::new(-1.0, 0.0)),
    };
    let to = nearest_axis(towards - vec(face) * towards.dot(vec(face)));
    let across = screen.rot90();
    let tip = projection.middle + screen * STEP_REACH;
    let base = tip - screen * STEP_HALF;
    (Part::Step { side, to }, [tip, base + across * STEP_HALF, base - across * STEP_HALF])
}

/// The axis direction nearest `v`.
fn nearest_axis(v: Vec3) -> Dir {
    let a = v.abs();
    let sign = |c: f32| match c < 0.0 {
        true => -1,
        false => 1,
    };
    match (a.x >= a.y && a.x >= a.z, a.y >= a.z) {
        (true, _) => [sign(v.x), 0, 0],
        (false, true) => [0, sign(v.y), 0],
        (false, false) => [0, 0, sign(v.z)],
    }
}

/// Whether the convex polygon `corners` holds `at` (either winding).
fn contains(corners: &[Pos2; 4], at: Pos2) -> bool {
    let sides = (0..4).map(|i| {
        let (a, b) = (corners[i], corners[(i + 1) % 4]);
        (b - a).x * (at - a).y - (b - a).y * (at - a).x
    });
    let (mut left, mut right) = (false, false);
    for side in sides {
        left |= side > 0.0;
        right |= side < 0.0;
    }
    !(left && right)
}

fn vec(dir: Dir) -> Vec3 {
    Vec3::new(f32::from(dir[0]), f32::from(dir[1]), f32::from(dir[2]))
}
