//! The link with Autodesk Fusion's add-in: the host's `FusionService` as the `FusionPort`. The
//! service carries what the add-in sends, read by its wire protocol
//! (`openspindle_formats::platform::fusion`); here it is put in the port's terms: its designs
//! and sends, a setup's part made one GLB, and a sent fixture's tree a composition with a GLB per
//! node, of the node's exact geometry where Fusion's STEP of the fixture holds it.
//!
//! The service listens for the add-in's pairing offers once `status()` is first called on the
//! tokio runtime (the app's core follows the status from a task there). `HostFusion::default()`
//! keeps the connection for the session only; `HostFusion::kept()` keeps it in the system's key
//! store across launches.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use openspindle_cad::{Part, StepModel};

use openspindle_domain::geometry::rotation::Frame3;
use openspindle_domain::models::composition::{Alias, Node, NodeId, NodePath, Point};
use openspindle_domain::models::geometry::FeatureOfSize;
use openspindle_domain::models::model::MODEL_LIMITS;
use openspindle_formats::import::fusion::naming::{fusion_key, model_name};
use openspindle_formats::import::fusion::sent_design::with_joints;
use openspindle_formats::import::fusion::setup::FUSION_ALIAS;
use openspindle_formats::models::glb::{
    GlbDecal, GlbOptions, GlbRun, MeshInput, write_glb_bodies, write_glb_runs,
};
use openspindle_formats::platform::fusion::{
    self as wire, FusionBody, FusionDecal, FusionFeature, FusionFixtureSend, FusionFrame, FusionNode,
    FusionPart, FusionPoint, FusionTreeSend, INVALID_RESPONSE,
};
use openspindle_host::fusion::{
    FusionCredentials, FusionError, FusionFailure, FusionService, FusionSnapshot,
};
use openspindle_host::fusion_credentials::FileCredentials;
use openspindle_ports::host::{
    FusionDocument, FusionFixtureSendRequest, FusionModel, FusionProgram, FusionProgramFile,
    FusionSendRequest, FusionSentSetup, FusionStatus, FusionTree, PairingRequest, SentMesh, attach_point_id,
};
use openspindle_ports::{BoxFuture, FusionPort, HostError};
use serde_json::{Map, Value};
use tokio::sync::watch;

pub struct HostFusion {
    service: Arc<FusionService>,
    status: Arc<watch::Sender<FusionStatus>>,
    started: AtomicBool,
    /// The service's listener, while subscribed.
    listener: Mutex<Option<u64>>,
}

impl std::fmt::Debug for HostFusion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HostFusion").field("status", &*self.status.borrow()).finish_non_exhaustive()
    }
}

/// The connection for this session only: nothing is kept on disk.
impl Default for HostFusion {
    fn default() -> Self {
        Self::with_credentials(None)
    }
}

impl Drop for HostFusion {
    fn drop(&mut self) {
        if let Some(id) = self.listener.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).take() {
            self.service.unsubscribe(id);
        }
        self.service.dispose();
    }
}

fn status_of(snapshot: &FusionSnapshot) -> FusionStatus {
    FusionStatus {
        connected: snapshot.connected,
        request: snapshot.request.as_ref().map(|request| PairingRequest {
            request_id: request.request_id.clone(),
            expires_at: request.expires_at,
        }),
        discovery_error: snapshot.discovery_error.clone(),
        send: snapshot.send.clone().map(send_of),
        send_waiting: snapshot.send_waiting,
        fixture_send: snapshot.fixture_send.clone().map(fixture_send_of),
    }
}

/// A confirmed fixture send in the port's terms.
pub fn fixture_send_of(send: FusionFixtureSend) -> FusionFixtureSendRequest {
    FusionFixtureSendRequest {
        id: send.id,
        key: fusion_key(&send.fixture_name),
        name: send.fixture_name,
        document_name: send.document_name,
        document_id: send.document_id,
        expires_at: send.expires_at,
    }
}

/// A confirmed send in the port's terms.
pub fn send_of(send: wire::FusionSend) -> FusionSendRequest {
    FusionSendRequest {
        id: send.id,
        setup_name: send.setup_name,
        document_name: send.document_name,
        document_id: send.document_id,
        setup_id: send.setup_id,
        project: send.project.map(std::path::PathBuf::from),
        expires_at: send.expires_at,
        setups: send
            .setups
            .into_iter()
            .map(|setup| FusionSentSetup { name: setup.name, setup_id: setup.setup_id })
            .collect(),
    }
}

impl HostFusion {
    /// The connection kept in the app's data folder (`user_data`), so the pairing lasts across
    /// launches; the app's.
    pub fn kept(user_data: &std::path::Path) -> Self {
        Self::with_credentials(Some(Box::new(FileCredentials::new(user_data))))
    }

    /// The connection kept in `credentials` between sessions; None keeps it for the session.
    pub fn with_credentials(credentials: Option<Box<dyn FusionCredentials>>) -> Self {
        Self::with_service(FusionService::new(credentials, |message| log::warn!("{message}")))
    }

    /// The connection for this session only, to an add-in at other loopback ports than the real
    /// one's: a stand-in's, for checks.
    pub fn at_ports(bridge: u16, discovery: u16) -> Self {
        let service = FusionService::new(None, |message| log::warn!("{message}"))
            .with_bridge_port(bridge)
            .with_discovery_port(discovery);
        Self::with_service(service)
    }

    /// The port over `service`, such as one a test points at its own bridge.
    pub fn with_service(service: FusionService) -> Self {
        Self {
            service: Arc::new(service),
            status: Arc::new(watch::channel(FusionStatus::default()).0),
            started: AtomicBool::new(false),
            listener: Mutex::new(None),
        }
    }

    /// Starts the service and follows its snapshots, once, when called on the runtime. The
    /// service keeps that runtime for what its plain methods start from the app's own thread
    /// (disconnecting revokes the token there).
    fn start(&self) {
        if tokio::runtime::Handle::try_current().is_err() || self.started.swap(true, Ordering::SeqCst) {
            return;
        }
        let status = self.status.clone();
        let id = self.service.subscribe(move |snapshot| {
            status.send_replace(status_of(snapshot));
        });
        *self.listener.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(id);
        self.service.start();
    }
}

/// The service's failure in the port's terms; its Display is the user's message. An answer the
/// contract refuses reads as a format error, the rest as refusals.
pub fn host_error_of(error: FusionError) -> HostError {
    let message = error.to_string();
    match error {
        FusionError::Failed { failure: FusionFailure::Failed, .. } => HostError::Format(message),
        FusionError::Cancelled | FusionError::Failed { .. } => HostError::Refused(message),
    }
}

/// A listed design in the port's terms.
pub fn document_of(document: wire::FusionDocumentSummary) -> FusionDocument {
    let wire::FusionDocumentSummary { id, name, project_name, open, setup_count, updated_at } = document;
    let key = fusion_key(&name);
    FusionDocument { id, name, key, project_name, open, setup_count, updated_at }
}

/// A sent setup's posted program in the port's terms.
pub fn program_file_of(program: wire::FusionProgram) -> FusionProgramFile {
    let wire::FusionProgram {
        id,
        name,
        document_name,
        document_id,
        operation_id,
        setup_id,
        setup_name,
        file_name,
        contents,
        sidecar,
        operations,
    } = program;
    FusionProgramFile {
        program: FusionProgram {
            id,
            name,
            document_id,
            document_name,
            operation_id,
            setup_id,
            setup_name,
            operations,
        },
        file_name,
        nc: Arc::from(contents),
        sidecar: sidecar.map(Arc::from),
    }
}

fn invalid() -> HostError {
    HostError::Format(INVALID_RESPONSE.to_owned())
}

/// The most triangles a setup's model may have (`MODEL_LIMITS.triangles`).
const MAX_MODEL_TRIANGLES: usize = 1_000_000;

/// A body the add-in meshed whose triangles do not fit in one model.
fn invalid_mesh() -> HostError {
    HostError::Format("Fusion sent a mesh that is not whole triangles.".to_owned())
}

/// Triangles in one colour: how many, and the colour (sRGB), None for the model's.
type Run = (usize, Option<[u8; 3]>);

/// A run of a body's triangles in `mesh`: its body, its first index, its indices and its colour.
type MeshRun = (usize, usize, usize, Option<[u8; 3]>);

/// A body's triangles by colour: each of its runs the next of its triangles, in its own colour
/// or, without one, the body's; one run of them all, in the body's colour, without runs.
fn body_runs(body: &FusionBody) -> Vec<Run> {
    match &body.runs {
        None => vec![(body.indices.len() / 3, body.color)],
        Some(runs) => runs.iter().map(|run| (run.triangles, run.color.or(body.color))).collect(),
    }
}

/// An sRGB channel, 0–255, as glTF's linear base colour.
fn linear(channel: u8) -> f64 {
    let value = f64::from(channel) / 255.0;
    if value <= 0.04045 { value / 12.92 } else { ((value + 0.055) / 1.055).powf(2.4) }
}

/// A frame the add-in sent, as a frame.
fn frame_of(frame: &FusionFrame) -> Frame3 {
    let [x, y, z] = frame.axes;
    Frame3 { origin: frame.origin, x, y, z }
}

/// A direction the add-in sent (of length 1 to its rounding), made a unit vector.
fn unit(axis: [f64; 3]) -> [f64; 3] {
    let length = axis.iter().map(|value| value * value).sum::<f64>().sqrt();
    axis.map(|value| value / length + 0.0)
}

/// A setup's part as the add-in sent it, in its design's coordinates: its design's tree read as a
/// fixture's is (`tree_node`), with the setup's WCS's frame in the design, which places it on the
/// setup. None without a root or without triangles. A part whose WCS is not square and
/// right-handed is refused.
fn part_model_of(part: &FusionPart) -> Result<Option<FusionModel>, HostError> {
    let Some(root) = &part.root else { return Ok(None) };
    let wcs = frame_of(part.wcs.as_ref().ok_or_else(invalid)?);
    if !wcs.is_rigid() {
        let reason = "its work coordinate system is not square and right-handed";
        return Err(HostError::Format(format!("Fusion sent a part that cannot be placed: {reason}.")));
    }
    let mut read = TreeRead::default();
    let root = tree_node(root, PART_NODE, NodePath::root(), &Frame3::IDENTITY, &mut read)?;
    if read.meshes.is_empty() {
        return Ok(None);
    }
    let meshes = read.meshes.into_iter().map(|(path, mesh)| (path, mesh.glb)).collect();
    Ok(Some(FusionModel { root, meshes, wcs }))
}

/// The id a part's root reads with, until the project's part model names it.
const PART_NODE: &str = "part";

/// A decal the add-in sent, as the GLB draws it over its part.
fn decal_of(decal: &FusionDecal) -> GlbDecal {
    let wide = |values: &[f32]| values.iter().map(|value| f64::from(*value)).collect::<Vec<f64>>();
    GlbDecal {
        name: decal.name.clone(),
        mesh: MeshInput {
            positions: wide(&decal.positions),
            normals: wide(&decal.normals),
            indices: decal.indices.clone(),
            faces: Vec::new(),
        },
        uvs: wide(&decal.uvs),
        mime_type: decal.mime_type.mime_type().to_owned(),
        image: decal.image.clone(),
        opacity: decal.opacity,
    }
}

/// The add-in's meshed bodies as one GLB named `name`, with `decals` over them, placed by
/// `frame` from the coordinates they come in, a primitive per body that has triangles; None
/// without triangles. Of more than one colour, each of those primitives is one per colour, marked
/// as one body's (`write_glb_runs`), triangles without a colour in the one covering the most.
fn bodies_glb(
    bodies: &[FusionBody],
    decals: &[GlbDecal],
    name: &str,
    frame: &Frame3,
) -> Result<Option<Vec<u8>>, HostError> {
    let mut mesh = MeshInput::default();
    // Where each body's triangles start in `mesh`'s indices, and its vertices in its positions.
    let mut starts: Vec<(usize, u32)> = Vec::new();
    // Triangles per appearance colour, in the order the colours come.
    let mut colors: Vec<([u8; 3], usize)> = Vec::new();
    // Each run of a body's triangles in one colour: its body, its first index in `mesh`, its
    // indices and its colour.
    let mut runs: Vec<MeshRun> = Vec::new();
    for (body_index, body) in bodies.iter().enumerate() {
        let base = u32::try_from(mesh.positions.len() / 3).map_err(|_| invalid_mesh())?;
        let mut first = mesh.indices.len();
        for (triangles, color) in body_runs(body) {
            runs.push((body_index, first, triangles * 3, color));
            first += triangles * 3;
            let Some(color) = color else { continue };
            match colors.iter_mut().find(|(seen, _)| *seen == color) {
                Some((_, count)) => *count += triangles,
                None => colors.push((color, triangles)),
            }
        }
        starts.push((mesh.indices.len(), base));
        let placed = |values: &[f32], place: &dyn Fn([f64; 3]) -> [f64; 3]| -> Vec<f64> {
            values.as_chunks::<3>().0.iter().flat_map(|value| place(value.map(f64::from))).collect()
        };
        mesh.positions.extend(placed(&body.positions, &|point| frame.apply(point)));
        mesh.normals.extend(placed(&body.normals, &|normal| frame.turn(normal)));
        mesh.indices.extend(body.indices.iter().map(|index| index + base));
        if mesh.indices.len() / 3 > MAX_MODEL_TRIANGLES {
            return Err(HostError::Format("The Fusion model has too many triangles to show.".to_owned()));
        }
    }
    if mesh.indices.is_empty() {
        return Ok(None);
    }
    let mut options =
        GlbOptions { name: name.to_owned(), generator: "OpenSpindle".to_owned(), ..Default::default() };
    // The first of the colours covering the most triangles: the model's appearance, and the
    // colour of its triangles without one.
    let shown = colors.iter().fold(None, |best: Option<([u8; 3], usize)>, &(color, count)| match best {
        Some((_, most)) if most >= count => best,
        _ => Some((color, count)),
    });
    let shown = shown.map(|(color, _)| color);
    if let Some([red, green, blue]) = shown {
        options.color = Some([linear(red), linear(green), linear(blue)]);
        let mut appearance = Map::new();
        appearance.insert("color".into(), Value::from(format!("#{red:02x}{green:02x}{blue:02x}")));
        appearance.insert("source".into(), Value::from("Autodesk Fusion"));
        let mut extras = Map::new();
        extras.insert("appearance".into(), Value::Object(appearance));
        options.extras = Some(extras);
    }
    // Each run in its colour, else the one shown.
    let runs: Vec<MeshRun> = runs
        .into_iter()
        .filter(|(_, _, count, _)| *count > 0)
        .map(|(body, first, count, color)| (body, first, count, color.or(shown)))
        .collect();
    let single = runs.windows(2).all(|pair| pair[0].3 == pair[1].3);
    let glb = match single {
        true => write_glb_bodies(&apart_bodies(&mesh, &starts), decals, &options),
        false => write_glb_runs(&coloured_runs(&mesh, &runs), decals, &options),
    }
    .map_err(HostError::Format)?;
    Ok(Some(glb))
}

/// `runs` of `mesh`'s triangles (each its body, first index, indices and colour) as a run per body
/// and colour, in the order they come, each with the vertices its triangles use.
fn coloured_runs(mesh: &MeshInput, runs: &[MeshRun]) -> Vec<GlbRun> {
    let mut grouped: Vec<(usize, Option<[u8; 3]>, Vec<u32>)> = Vec::new();
    for &(body, first, count, color) in runs {
        let Some(indices) = mesh.indices.get(first..first + count) else { continue };
        match grouped.iter_mut().find(|(held, seen, _)| *held == body && *seen == color) {
            Some((_, _, held)) => held.extend_from_slice(indices),
            None => grouped.push((body, color, indices.to_vec())),
        }
    }
    let vertices = mesh.positions.len() / 3;
    grouped
        .into_iter()
        .map(|(body, color, indices)| {
            // Each vertex's place in the run, as its triangles first use it.
            let mut placed = vec![u32::MAX; vertices];
            let mut run = MeshInput::default();
            for index in &indices {
                let Some(slot) = placed.get_mut(*index as usize) else { continue };
                if *slot == u32::MAX {
                    *slot = (run.positions.len() / 3) as u32;
                    let at = *index as usize * 3;
                    run.positions.extend_from_slice(mesh.positions.get(at..at + 3).unwrap_or(&[0.0; 3]));
                    run.normals.extend_from_slice(mesh.normals.get(at..at + 3).unwrap_or(&[0.0, 0.0, 1.0]));
                }
                run.indices.push(*slot);
            }
            GlbRun {
                mesh: run,
                color: color.map(|[red, green, blue]| [linear(red), linear(green), linear(blue)]),
                body,
            }
        })
        .collect()
}

/// `mesh` split back into its bodies, each starting at `starts` (its first index and vertex),
/// those with triangles: each body's vertices and its indices into them.
fn apart_bodies(mesh: &MeshInput, starts: &[(usize, u32)]) -> Vec<MeshInput> {
    let vertices = (mesh.positions.len() / 3) as u32;
    let mut bodies = Vec::with_capacity(starts.len());
    for (index, &(first, base)) in starts.iter().enumerate() {
        let (last, end) = starts.get(index + 1).copied().unwrap_or((mesh.indices.len(), vertices));
        let (Some(indices), true) = (mesh.indices.get(first..last), first < last) else { continue };
        let (from, to) = (base as usize * 3, end as usize * 3);
        let (Some(positions), Some(normals)) = (mesh.positions.get(from..to), mesh.normals.get(from..to))
        else {
            continue;
        };
        bodies.push(MeshInput {
            positions: positions.to_vec(),
            normals: normals.to_vec(),
            indices: indices.iter().map(|index| index - base).collect(),
            faces: Vec::new(),
        });
    }
    bodies
}

/// A point named `os:…` of a node, in its own frame: named without Fusion's `os:` (Fusion's name
/// its Fusion alias), its id from its name among the node's points so far, a hole, pin or slot
/// and its direction only where the geometry it was made of says them.
fn named_point(point: &FusionPoint, taken: &[Point]) -> Point {
    let name = match point.name.strip_prefix("os:").map(str::trim) {
        Some(name) if !name.is_empty() => name.to_owned(),
        _ => point.name.clone(),
    };
    // The add-in's tag: a hole or slot is an internal feature of size, a pin an external one.
    let feature = point.feature.map(|feature| match feature {
        FusionFeature::Hole | FusionFeature::Slot => FeatureOfSize::Internal,
        FusionFeature::Pin => FeatureOfSize::External,
    });
    let alias = Alias { importer: FUSION_ALIAS.to_owned(), name: point.name.clone(), offset: [0.0; 3] };
    Point {
        id: attach_point_id(&name, taken.iter().map(|held| held.id.as_str())),
        name,
        position: point.at,
        direction: point.axis.map(unit),
        feature,
        aliases: vec![alias],
    }
}

/// Each node's bodies as one GLB, by its path, as reading a tree has found them so far.
#[derive(Default)]
struct TreeRead {
    meshes: Vec<(NodePath, SentMesh)>,
    /// Each node's own bodies in Fusion's STEP of the tree (`step_bodies`), by its path.
    step: HashMap<NodePath, Part>,
}

/// A node of a sent tree, of id `id` at `path`, as a node of the composition mounted where its
/// frame is in its parent now, with its points and children; its bodies one GLB in its own frame
/// placed by `own`, kept in `read`: of their exact geometry where Fusion's STEP holds them
/// (`TreeRead::step`) and the node has no decals, its vertices naming their faces; else as Fusion
/// meshed them, each body its own primitive (the part collides as its bodies, `measure_bodies`).
fn tree_node(
    node: &FusionNode,
    id: &str,
    path: NodePath,
    own: &Frame3,
    read: &mut TreeRead,
) -> Result<Node, HostError> {
    let decals: Vec<GlbDecal> = node.decals.iter().map(decal_of).collect();
    let exact = read.step.get(&path).filter(|_| decals.is_empty());
    let mesh = match exact {
        Some(part) => {
            let (asset, glb) =
                crate::host::models::part_model(&node.name, part).map_err(HostError::Format)?;
            Some(SentMesh {
                glb: Arc::from(glb),
                geometry: asset.geometry.map(|geometry| Arc::from(*geometry)),
            })
        }
        None => bodies_glb(&node.bodies, &decals, &node.name, own)?
            .map(|glb| SentMesh { glb: Arc::from(glb), geometry: None }),
    };
    if let Some(mesh) = mesh {
        if mesh.glb.len() as i64 > MODEL_LIMITS.mesh_bytes {
            return Err(HostError::Format(format!(
                "The part {} is too large to keep: at most 32 MiB of mesh.",
                node.name
            )));
        }
        read.meshes.push((path.clone(), mesh));
    }
    let mut points: Vec<Point> = Vec::with_capacity(node.points.len());
    for point in &node.points {
        points.push(named_point(point, &points));
    }
    let mut children: Vec<Node> = Vec::with_capacity(node.children.len());
    for child in &node.children {
        let child_id = child.id.as_deref().ok_or_else(invalid)?;
        children.push(tree_node(
            child,
            child_id,
            path.child(&NodeId::new(child_id)),
            &Frame3::IDENTITY,
            read,
        )?);
    }
    Ok(Node { transform: frame_of(&node.frame), points, children, ..Node::empty(id, &node.name) })
}

/// How far apart an occurrence's frame may be as Fusion's tree and its STEP say it: mm for its
/// origin, and its axes as unit vectors. Both say Fusion's one transform, rounded.
const SAME_ORIGIN: f64 = 1e-4;
const SAME_AXIS: f64 = 1e-6;

/// Whether `a` and `b` are one frame (`SAME_ORIGIN`, `SAME_AXIS`).
fn same_frame(a: &Frame3, b: &Frame3) -> bool {
    let near = |p: [f64; 3], q: [f64; 3], within: f64| (0..3).all(|axis| (p[axis] - q[axis]).abs() <= within);
    near(a.origin, b.origin, SAME_ORIGIN)
        && [(a.x, b.x), (a.y, b.y), (a.z, b.z)].iter().all(|(p, q)| near(*p, *q, SAME_AXIS))
}

/// Whether a sent node or one below it has bodies.
fn has_bodies(node: &FusionNode) -> bool {
    !node.bodies.is_empty() || node.children.iter().any(has_bodies)
}

/// Each sent node's own bodies in `step`, Fusion's STEP of the sent component, as one part in the
/// node's own frame, by its path. The two trees are one design's: the STEP's one root is the
/// root's; below a node's occurrence, each of its children is the occurrence of the child's
/// name and frame in its parent's (the first of them not taken), and its own bodies are the
/// parts there that are none of its children, or its occurrence itself where that is a part, as
/// many as Fusion meshed. Why not where they differ.
pub fn step_bodies(root: &FusionNode, step: &StepModel) -> Result<HashMap<NodePath, Part>, String> {
    let [occurrence] = step.children(None)[..] else {
        return Err("its STEP has more than one root".to_owned());
    };
    let mut bodies = HashMap::new();
    walk_step(root, step, occurrence, NodePath::root(), &mut bodies)?;
    Ok(bodies)
}

fn walk_step(
    node: &FusionNode,
    step: &StepModel,
    occurrence: usize,
    path: NodePath,
    bodies: &mut HashMap<NodePath, Part>,
) -> Result<(), String> {
    let below = step.children(Some(occurrence));
    let mut taken = vec![false; below.len()];
    for child in &node.children {
        let frame = frame_of(&child.frame);
        let found = below.iter().zip(&taken).position(|(&index, taken)| {
            let held = &step.occurrences[index];
            !taken && held.name == child.name && same_frame(&held.frame, &frame)
        });
        match found {
            Some(at) => {
                taken[at] = true;
                let id = child.id.as_deref().ok_or("a part has no id")?;
                walk_step(child, step, below[at], path.child(&NodeId::new(id)), bodies)?;
            }
            None if has_bodies(child) => {
                return Err(format!("{} is not in it where Fusion has it", child.name));
            }
            None => {}
        }
    }
    let held = &step.occurrences[occurrence];
    let mut own: Vec<(&Part, Frame3)> = held
        .part
        .and_then(|part| step.parts.get(part))
        .map(|part| (part, Frame3::IDENTITY))
        .into_iter()
        .collect();
    for (&index, taken) in below.iter().zip(&taken) {
        if *taken {
            continue;
        }
        let other = &step.occurrences[index];
        let part = other.part.and_then(|part| step.parts.get(part));
        match part {
            Some(part) => own.push((part, other.frame)),
            None => return Err(format!("{} holds {}, which is none of its parts", node.name, other.name)),
        }
    }
    if own.len() != node.bodies.len() {
        return Err(format!(
            "{} has {} bodies in it, and Fusion meshed {}",
            node.name,
            own.len(),
            node.bodies.len()
        ));
    }
    if !own.is_empty() {
        bodies.insert(path, Part::merged(&node.name, own));
    }
    Ok(())
}

/// A fixture as the add-in sent its tree: its nodes as composition nodes (the root's frame the
/// identity) with Fusion's slides and turns as their joints (`sent_design::with_joints`), and a
/// GLB of each one's bodies in its own frame, of their exact geometry where the STEP Fusion sent
/// with it holds them (`step_bodies`); as Fusion meshed them where it sent none, or its STEP is
/// not the tree it sent. Blocking: the STEP is read and meshes are written here.
pub fn tree_of(tree: &FusionTreeSend) -> Result<FusionTree, HostError> {
    let step = match &tree.step {
        Some(bytes) => {
            match openspindle_cad::read_step(bytes).and_then(|step| step_bodies(&tree.root, &step)) {
                Ok(bodies) => bodies,
                Err(reason) => {
                    log::warn!("Fusion's STEP of {} is left out, its meshes kept: {reason}", tree.name);
                    HashMap::new()
                }
            }
        }
        None => {
            log::info!("Fusion sent {} without a STEP: its meshes are kept, without faces.", tree.name);
            HashMap::new()
        }
    };
    let mut read = TreeRead { meshes: Vec::new(), step };
    let root = tree_node(&tree.root, &tree.id, NodePath::root(), &Frame3::IDENTITY, &mut read)?;
    if read.meshes.is_empty() {
        return Err(HostError::Format(format!("Fusion sent the fixture {} without triangles.", tree.name)));
    }
    Ok(FusionTree {
        name: model_name(&tree.name).to_owned(),
        document_name: tree.document_name.clone(),
        root: with_joints(root, &tree.joints, &tree.name),
        meshes: read.meshes,
    })
}

impl FusionPort for HostFusion {
    fn status(&self) -> watch::Receiver<FusionStatus> {
        self.start();
        self.status.subscribe()
    }

    fn pair(&self, request_id: String, code: String) -> BoxFuture<'_, Result<(), HostError>> {
        Box::pin(async move { self.service.connect(&request_id, &code).await.map_err(host_error_of) })
    }

    fn dismiss_pairing(&self, request_id: String) {
        self.service.dismiss_pairing(&request_id);
    }

    fn documents(&self) -> BoxFuture<'_, Result<Vec<FusionDocument>, HostError>> {
        Box::pin(async move {
            let documents = self.service.documents().await.map_err(host_error_of)?;
            Ok(documents.into_iter().map(document_of).collect())
        })
    }

    fn send_document(&self, id: String) -> BoxFuture<'_, Result<(), HostError>> {
        Box::pin(async move { self.service.send_document(&id).await.map_err(host_error_of) })
    }

    fn send_setup(&self, document: String, setup: i64) -> BoxFuture<'_, Result<(), HostError>> {
        Box::pin(async move { self.service.send_setup(&document, setup).await.map_err(host_error_of) })
    }

    fn thumbnail(&self, id: String, size: [u32; 2]) -> BoxFuture<'_, Result<Option<Arc<[u8]>>, HostError>> {
        Box::pin(async move {
            let png = self.service.thumbnail(&id, size).await.map_err(host_error_of)?;
            Ok(png.map(Arc::from))
        })
    }

    fn disconnect(&self) {
        self.service.disconnect();
    }

    fn send_info(&self, id: String) -> BoxFuture<'_, Result<FusionSendRequest, HostError>> {
        Box::pin(async move { self.service.send_info(&id).await.map(send_of).map_err(host_error_of) })
    }

    fn send_program(&self, id: String, setup: usize) -> BoxFuture<'_, Result<FusionProgramFile, HostError>> {
        Box::pin(async move {
            self.service.send_program(&id, setup).await.map(program_file_of).map_err(host_error_of)
        })
    }

    fn send_part(&self, id: String, setup: usize) -> BoxFuture<'_, Result<Option<FusionModel>, HostError>> {
        Box::pin(async move {
            let part = self.service.send_part(&id, setup).await.map_err(host_error_of)?;
            tokio::task::spawn_blocking(move || part_model_of(&part))
                .await
                .map_err(|error| HostError::Format(format!("Reading the Fusion part stopped: {error}")))?
        })
    }

    fn link_send(&self, id: String, project: std::path::PathBuf) -> BoxFuture<'_, Result<(), HostError>> {
        Box::pin(async move {
            let Some(path) = project.to_str() else {
                return Err(HostError::Refused(
                    "Autodesk Fusion can keep only a project path of plain text.".to_owned(),
                ));
            };
            self.service.link_send(&id, path).await.map_err(host_error_of)
        })
    }

    fn dismiss_send(&self, id: String) {
        self.service.dismiss_send(&id);
    }

    fn sidecar(&self, nc: std::path::PathBuf) -> BoxFuture<'_, Option<Arc<str>>> {
        Box::pin(async move {
            let found =
                tokio::task::spawn_blocking(move || openspindle_host::fusion_sidecar::sidecar_for(&nc));
            found.await.ok().flatten().map(Arc::from)
        })
    }

    fn send_tree(&self, id: String) -> BoxFuture<'_, Result<FusionTree, HostError>> {
        Box::pin(async move {
            let tree = self.service.send_tree(&id).await.map_err(host_error_of)?;
            tokio::task::spawn_blocking(move || tree_of(&tree))
                .await
                .map_err(|error| HostError::Format(format!("Reading the Fusion fixture stopped: {error}")))?
        })
    }
}
