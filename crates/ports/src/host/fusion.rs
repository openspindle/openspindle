//! The link with Autodesk Fusion's add-in.

use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use openspindle_domain::geometry::rotation::Frame3;
use openspindle_domain::models::composition::{Node, NodePath};
use openspindle_domain::models::geometry::Geometry;
use openspindle_domain::operations::operation::CamOperation;

use crate::Millis;

/// A pairing the add-in offers: the user enters the six-digit code it shows.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairingRequest {
    pub request_id: String,
    pub expires_at: Millis,
}

/// Whether the add-in is paired, the pairing under way, and why it cannot listen.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FusionStatus {
    pub connected: bool,
    pub request: Option<PairingRequest>,
    /// "Cannot listen…": why the app does not hear the add-in.
    pub discovery_error: Option<String>,
    /// A Fusion setup sent with Send to OpenSpindle that the add-in confirmed, until it is taken,
    /// dismissed or expires.
    #[serde(default)]
    pub send: Option<FusionSendRequest>,
    /// A send that came while the app was not connected: asked for once it connects.
    #[serde(default)]
    pub send_waiting: bool,
    /// A Fusion design sent with Send Fixture to OpenSpindle that the add-in confirmed, until it
    /// is taken, dismissed or expires.
    #[serde(default)]
    pub fixture_send: Option<FusionFixtureSendRequest>,
}

/// A fixture sent with Send Fixture to OpenSpindle, as the add-in confirmed it: its name (a
/// definition of that name in the library is the one it updates) and its design.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FusionFixtureSendRequest {
    pub id: String,
    pub name: String,
    /// What the Models library finds it by (`ModelInfo::key`).
    pub key: String,
    pub document_name: String,
    /// The document's lineage id; None for a document never saved.
    pub document_id: Option<String>,
    pub expires_at: Millis,
}

/// A design sent with Send Fixture to OpenSpindle, as the add-in sent its tree
/// (`POST /v3/sends/{id}/tree`), in millimetres: its root and the occurrences below it as nodes,
/// each mounted in its parent with Fusion's joint between them at its 0, its points named `os:…`
/// in its own frame and drawing nothing yet, and the bodies of each that has any as one GLB in
/// its own frame (by its path).
#[derive(Clone, Debug, PartialEq)]
pub struct FusionTree {
    pub name: String,
    pub document_name: String,
    pub root: Node,
    pub meshes: Vec<(NodePath, SentMesh)>,
}

/// A node's bodies as a sent tree draws them: a GLB in its own frame, and their exact geometry
/// where Fusion's STEP of the design held them, whose faces the GLB's vertices then name.
#[derive(Clone, Debug, PartialEq)]
pub struct SentMesh {
    pub glb: Arc<[u8]>,
    pub geometry: Option<Arc<Geometry>>,
}

/// A Fusion setup sent with Send to OpenSpindle, as the add-in confirmed it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FusionSendRequest {
    pub id: String,
    pub setup_name: String,
    pub document_name: String,
    /// The document's lineage id; None for a document never saved.
    pub document_id: Option<String>,
    /// The setup's id in its document, which saving and reloading keep.
    pub setup_id: Option<i64>,
    /// The project the Fusion document links; None before its first send.
    pub project: Option<PathBuf>,
    pub expires_at: Millis,
    /// The NC programs of a send of several, in order, each with its setup: a setup's, or one per
    /// tool of a setup the add-in posts so (as Fusion for Personal Use posts a setup that changes
    /// tools), each Fusion setup a setup (`setup_name` says how many setups); empty for a send of one.
    #[serde(default)]
    pub setups: Vec<FusionSentSetup>,
}

/// One NC program of a send of several: its setup's name and id in its document.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FusionSentSetup {
    pub name: String,
    pub setup_id: i64,
}

impl FusionSendRequest {
    /// How many NC programs the send has: one, or its several (`setups`).
    pub fn setup_count(&self) -> usize {
        self.setups.len().max(1)
    }
}

/// A sent setup's NC program, as the add-in posted it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FusionProgram {
    /// The send's id: for this Fusion session only; `document_id` and `operation_id` find the
    /// setup again later.
    pub id: String,
    /// The setup's name.
    pub name: String,
    /// Its document's lineage id, the same for all its versions; None for a document never saved.
    pub document_id: Option<String>,
    pub document_name: String,
    /// The setup's id within its Fusion document; kept across save and reload.
    pub operation_id: i64,
    /// The setup's id again, kept across save and reload: the NC programs of one setup (one per
    /// tool of a setup the add-in posts so) go to one setup.
    pub setup_id: Option<i64>,
    /// That setup's name.
    pub setup_name: Option<String>,
    /// The operations it posted, in their order, each with its spindle speeds and feedrates.
    pub operations: Vec<CamOperation>,
}

/// A design in Fusion's active project, open in Fusion or not, whose setups the add-in can send.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FusionDocument {
    /// Its data file's lineage id: `FusionProgram::document_id` of its sent setups.
    pub id: String,
    pub name: String,
    /// What a model of the Models library is found by (`ModelInfo::key`): the model the design
    /// is, when the library has it.
    pub key: String,
    pub project_name: String,
    /// Open in Fusion.
    pub open: bool,
    /// Its CAM setups, counted while it is open; None while it is not.
    pub setup_count: Option<u32>,
    /// When its file last changed in Fusion's project.
    #[serde(default)]
    pub updated_at: Option<Millis>,
}

/// A sent setup's part as the add-in sent it (a send's `part`), in its design's coordinates
/// (millimetres, Z up): its design's own component as the root and below it the occurrences the
/// setup's models are or are in, each mounted where it is in its parent and drawing nothing yet,
/// the bodies of each that has any as one GLB in its own frame (by its path); and the setup's
/// work coordinates in the design's, which place it on the setup.
#[derive(Clone, Debug, PartialEq)]
pub struct FusionModel {
    pub root: Node,
    pub meshes: Vec<(NodePath, Arc<[u8]>)>,
    /// The work coordinates' frame in the design: a work point `p` is at `wcs.apply(p)` in it.
    pub wcs: Frame3,
}

/// A sent setup's program as the add-in posted it.
#[derive(Clone, Debug, PartialEq)]
pub struct FusionProgramFile {
    pub program: FusionProgram,
    /// The file name it would have on disk.
    pub file_name: String,
    pub nc: Arc<str>,
    /// What OpenSpindle's cascading post wrote of the setup beside the NC (its sidecar's text);
    /// None when the setup's NC program ran no such post.
    pub sidecar: Option<Arc<str>>,
}

/// A point's id from its name, as a new point gets it: lower-case letters, digits and dashes
/// ("pin-front" for "Pin front"), numbered ("pin-front-2") where `taken` has it already.
pub fn attach_point_id<'a>(name: &str, taken: impl Iterator<Item = &'a str> + Clone) -> String {
    let mut base = String::new();
    for character in name.chars().flat_map(char::to_lowercase) {
        match character.is_alphanumeric() {
            true => base.push(character),
            false if !base.is_empty() && !base.ends_with('-') => base.push('-'),
            false => {}
        }
    }
    let base = match base.trim_end_matches('-') {
        "" => "point".to_owned(),
        trimmed => trimmed.to_owned(),
    };
    let (mut id, mut number) = (base.clone(), 2);
    while taken.clone().any(|held| held == id) {
        id = format!("{base}-{number}");
        number += 1;
    }
    id
}

/// OpenSpindle's add-in (OpenSpindleBridge) in Autodesk Fusion's add-ins folder, compared with the
/// one that comes with the app.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FusionAddIn {
    /// Installed when its files are the app's, byte for byte; Outdated when they differ.
    pub state: super::InstallState,
    /// Where Install puts it: Fusion's `AddIns/OpenSpindleBridge`, its full path; None where
    /// this system has no Fusion folder.
    pub target: Option<PathBuf>,
    /// Why it is NotFound, in words ("Autodesk Fusion is not installed.").
    pub reason: Option<String>,
}
