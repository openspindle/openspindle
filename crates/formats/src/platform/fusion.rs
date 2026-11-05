//! The OpenSpindle Bridge add-in's wire protocol (integrations/fusion360/OpenSpindleBridge):
//! every offer and answer it sends, as serde types that refuse keys they do not have, read and
//! checked here and nowhere else. The host only carries them (`openspindle_host::fusion`); the
//! adapters put them in the ports' terms.

use base64::Engine;
use openspindle_domain::operations::operation::{CamOperation, OPERATION_LIMITS, validate_nc};
use openspindle_domain::primitives::{trimmed, validate_text};
use openspindle_machine_contract::primitives::{has_control_character, utf16_length};
use openspindle_nc::numbers::trim_space;
use serde::de::{DeserializeOwned, Deserializer, Error as _};
use serde::{Deserialize, Serialize};

use super::files::{FileKind, FilePurpose, has_file_extension};

pub const FUSION_MAX_NC_BYTES: usize = OPERATION_LIMITS.nc_bytes;

/// What a check refuses an answer of the bridge's with, unless a field says more.
pub const INVALID_RESPONSE: &str =
    "Fusion returned an invalid response. Restart OpenSpindle Bridge in Fusion and retry.";

/// Why an answer of the add-in's is not read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FusionWireError {
    /// Not the payload's shape: where and how, for the log. The user is told `INVALID_RESPONSE`.
    #[error("{}", INVALID_RESPONSE)]
    Shape(String),
    /// The payload's shape, but not what the protocol allows, in words for the user.
    #[error("{0}")]
    Refused(String),
}

/// `bytes` as the payload `T`, its shape alone.
fn shape<T: DeserializeOwned>(bytes: &[u8]) -> Result<T, FusionWireError> {
    let mut json = serde_json::Deserializer::from_slice(bytes);
    serde_path_to_error::deserialize(&mut json).map_err(|error| FusionWireError::Shape(error.to_string()))
}

fn refused(message: impl Into<String>) -> FusionWireError {
    FusionWireError::Refused(message.into())
}

/// Nothing, or the invalid response when it does not `fit`.
fn fits(fit: bool) -> Result<(), FusionWireError> {
    fit.then_some(()).ok_or_else(|| refused(INVALID_RESPONSE))
}

/// No id twice.
fn unique<'a>(ids: impl Iterator<Item = &'a str>) -> bool {
    let mut ids: Vec<&str> = ids.collect();
    let count = ids.len();
    ids.sort_unstable();
    ids.dedup();
    ids.len() == count
}

/// An optional name, trimmed as `trimmed` trims names.
fn trimmed_option<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    let value: Option<String> = Option::deserialize(deserializer)?;
    Ok(value.map(|name| trim_space(&name).to_owned()))
}

/// Bytes the add-in sends as base64.
fn base64_bytes<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<u8>, D::Error> {
    let text = String::deserialize(deserializer)?;
    base64::engine::general_purpose::STANDARD.decode(text).map_err(D::Error::custom)
}

/// Bytes the add-in sends as base64, or null.
fn base64_option<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Vec<u8>>, D::Error> {
    let text: Option<String> = Option::deserialize(deserializer)?;
    text.map(|text| base64::engine::general_purpose::STANDARD.decode(text).map_err(D::Error::custom))
        .transpose()
}

/// Little-endian 32-bit values the add-in sends as base64.
fn words<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<[u8; 4]>, D::Error> {
    let bytes = base64_bytes(deserializer)?;
    let (words, rest) = bytes.as_chunks::<4>();
    match rest.is_empty() {
        true => Ok(words.to_vec()),
        false => Err(D::Error::custom("not whole 32-bit values")),
    }
}

fn floats<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<f32>, D::Error> {
    Ok(words(deserializer)?.into_iter().map(f32::from_le_bytes).collect())
}

fn indices<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<u32>, D::Error> {
    Ok(words(deserializer)?.into_iter().map(u32::from_le_bytes).collect())
}

/// zod's `z.uuid()`: 8-4-4-4-12 hex digits, an RFC 9562 version and variant.
pub fn is_uuid(value: &str) -> bool {
    let groups: Vec<&str> = value.split('-').collect();
    let lengths = [8, 4, 4, 4, 12];
    groups.len() == 5
        && groups
            .iter()
            .zip(lengths)
            .all(|(group, length)| group.len() == length && group.bytes().all(|b| b.is_ascii_hexdigit()))
        && matches!(groups[2].as_bytes()[0], b'1'..=b'8')
        && matches!(groups[3].as_bytes()[0].to_ascii_lowercase(), b'8' | b'9' | b'a' | b'b')
}

/// A connection's token as a pairing gives it: 43 characters of base64url.
pub fn is_token(value: &str) -> bool {
    value.len() == 43 && value.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// What the add-in announces by UDP on the loopback (`{"type", "version", "requestId",
/// "expiresAt", "kind"?}`): a pairing to confirm, or a send to ask for. Anything on the
/// computer can send one, so an offer is only ever confirmed with the add-in.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FusionOffer {
    #[serde(rename = "type")]
    pub offer: OfferType,
    pub version: u64,
    pub request_id: String,
    pub expires_at: u64,
    /// What a send is of; none for a setup's, and for a pairing.
    #[serde(default)]
    pub kind: Option<SendKind>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub enum OfferType {
    #[serde(rename = "openspindle.fusion.pairing")]
    Pairing,
    #[serde(rename = "openspindle.fusion.send")]
    Send,
}

/// What a send other than a setup's is of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SendKind {
    Fixture,
}

/// An offer as the add-in announces it (version 1, its request a UUID, a kind only for a
/// send); None for anything else, which is ignored.
pub fn read_offer(bytes: &[u8]) -> Option<FusionOffer> {
    let offer: FusionOffer = serde_json::from_slice(bytes).ok()?;
    let fit = offer.version == 1
        && is_uuid(&offer.request_id)
        && offer.expires_at > 0
        && (offer.offer == OfferType::Send || offer.kind.is_none());
    fit.then_some(offer)
}

/// A pairing the add-in offers (`GET /v1/pairing`, `{"requestId", "expiresAt"}`): the user
/// enters the six-digit code it shows.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PairingRequest {
    pub request_id: String,
    /// When it expires, ms since the epoch.
    pub expires_at: u64,
}

pub fn read_pairing(bytes: &[u8]) -> Result<PairingRequest, FusionWireError> {
    let pairing: PairingRequest = shape(bytes)?;
    fits(is_uuid(&pairing.request_id) && pairing.expires_at > 0)?;
    Ok(pairing)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PairingToken {
    token: String,
}

/// The connection's token a pairing gave (`POST /v1/pairing`, `{"token"}`).
pub fn read_token(bytes: &[u8]) -> Result<String, FusionWireError> {
    let PairingToken { token } = shape(bytes)?;
    fits(is_token(&token))?;
    Ok(token)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BridgeError {
    error: String,
}

/// The add-in's own words for a failure (`{"error"}`), within its limits; None without them.
pub fn read_bridge_error(bytes: &[u8]) -> Option<String> {
    let BridgeError { error } = serde_json::from_slice(bytes).ok()?;
    let message = error.trim();
    (!message.is_empty() && message.chars().count() <= 500 && !has_control_character(message))
        .then(|| message.to_owned())
}

/// A sent setup's NC program, posted from Autodesk Fusion (`FusionProgramSchema`): the send's id,
/// the setup's name and id (`operation_id`; `setup_id` and `setup_name` say the setup it is of),
/// its document's, the file name the post gives it, the NC, the sidecar OpenSpindle's
/// cascading post wrote with it, and the operations it posted, in their order, each with the
/// spindle speeds and feedrates Fusion has for it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FusionProgram {
    pub id: String,
    #[serde(deserialize_with = "trimmed")]
    pub name: String,
    #[serde(deserialize_with = "trimmed")]
    pub document_name: String,
    pub document_id: Option<String>,
    pub operation_id: i64,
    pub setup_id: Option<i64>,
    #[serde(deserialize_with = "trimmed_option")]
    pub setup_name: Option<String>,
    pub file_name: String,
    pub contents: String,
    /// What OpenSpindle's cascading post wrote of the setup beside the NC, its markers one a
    /// line, which importing reads as if they ended the NC; None from a program posted without
    /// it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sidecar: Option<String>,
    pub operations: Vec<CamOperation>,
}

/// The most operations a posted program says.
const FUSION_MAX_PROGRAM_OPERATIONS: usize = 500;

/// The most bytes a posted program's sidecar may hold.
pub const FUSION_MAX_SIDECAR_BYTES: usize = 256 * 1024;

/// A posted program's fields' checks beyond their shape.
fn summary_fits(
    id: &str,
    name: &str,
    document_name: &str,
    document_id: Option<&str>,
    operation_id: i64,
) -> bool {
    is_uuid(id)
        && validate_text(name).is_ok()
        && validate_text(document_name).is_ok()
        && document_id.is_none_or(|id| (1..=500).contains(&utf16_length(id)))
        && operation_id >= 0
}

/// The checks of a program's setup beyond their shape: an id of at least 0, a name as names are.
fn setup_fits(setup_id: Option<i64>, setup_name: Option<&str>) -> bool {
    setup_id.is_none_or(|id| id >= 0) && setup_name.is_none_or(|name| validate_text(name).is_ok())
}

/// `FusionFileNameSchema`: 1–200 characters, not starting with a dot, without path or reserved
/// characters or control characters, with a program file's extension.
pub fn is_safe_file_name(name: &str) -> bool {
    let reserved = |c: char| matches!(c, '/' | '\\' | ':' | '<' | '>' | '"' | '|' | '?' | '*');
    let mut characters = name.chars();
    (1..=200).contains(&utf16_length(name))
        && characters.next().is_some_and(|first| first != '.' && !reserved(first))
        && !characters.any(reserved)
        && !has_control_character(name)
        && has_file_extension(FileKind::Program, name, FilePurpose::Open)
}

impl FusionProgram {
    /// The checks beyond its shape, with the message of the first it fails.
    fn check(&self) -> Result<(), FusionWireError> {
        fits(
            summary_fits(
                &self.id,
                &self.name,
                &self.document_name,
                self.document_id.as_deref(),
                self.operation_id,
            ) && setup_fits(self.setup_id, self.setup_name.as_deref()),
        )?;
        if !is_safe_file_name(&self.file_name) {
            return Err(refused("Fusion must supply a safe NC file name."));
        }
        validate_nc(&self.contents).map_err(|invalid| refused(invalid.to_string()))?;
        // Lone surrogates cannot reach a Rust string: the JSON reader refuses them.
        if trim_space(&self.contents).is_empty() {
            return Err(refused("The Fusion NC program must contain valid UTF-8 text."));
        }
        fits(
            self.operations.len() <= FUSION_MAX_PROGRAM_OPERATIONS
                && self.operations.iter().all(|operation| {
                    validate_text(&operation.name).is_ok() && operation.feeds.validate().is_ok()
                }),
        )?;
        fits(
            self.sidecar
                .as_ref()
                .is_none_or(|sidecar| sidecar.len() <= FUSION_MAX_SIDECAR_BYTES && !sidecar.contains('\0')),
        )
    }
}

/// A program the bridge posted (a send's `post`), as the one asked for: `id`.
pub fn read_fusion_program(bytes: &[u8], id: &str) -> Result<FusionProgram, FusionWireError> {
    let program: FusionProgram = shape(bytes)?;
    fits(program.id == id)?;
    program.check()?;
    Ok(program)
}

/// The most designs the bridge lists of the active Fusion project.
pub const FUSION_MAX_DOCUMENTS: usize = 500;

/// A design in Fusion's active project, as the bridge lists it (`GET /v3/documents`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FusionDocumentSummary {
    /// Its data file's lineage id: a sent setup's `document_id`.
    pub id: String,
    #[serde(deserialize_with = "trimmed")]
    pub name: String,
    #[serde(deserialize_with = "trimmed")]
    pub project_name: String,
    /// Open in Fusion.
    pub open: bool,
    /// Its CAM setups, counted while it is open; None while it is not.
    pub setup_count: Option<u32>,
    /// When its data file last changed, ms since the epoch.
    pub updated_at: Option<u64>,
}

/// A data file's id as the bridge takes it in a route: 1–500 characters, no control characters.
pub fn is_document_id(id: &str) -> bool {
    (1..=500).contains(&utf16_length(id)) && !has_control_character(id)
}

impl FusionDocumentSummary {
    fn fits(&self) -> bool {
        is_document_id(&self.id)
            && validate_text(&self.name).is_ok()
            && validate_text(&self.project_name).is_ok()
            && (self.open || self.setup_count.is_none())
            && self.updated_at.is_none_or(|at| at > 0)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FusionDocuments {
    documents: Vec<FusionDocumentSummary>,
}

/// The designs a listing returned (`{"documents"}`): at most 500, each as its schema has it, no
/// id twice.
pub fn read_fusion_documents(bytes: &[u8]) -> Result<Vec<FusionDocumentSummary>, FusionWireError> {
    let FusionDocuments { documents } = shape(bytes)?;
    fits(documents.len() <= FUSION_MAX_DOCUMENTS && documents.iter().all(FusionDocumentSummary::fits))?;
    if !unique(documents.iter().map(|document| document.id.as_str())) {
        return Err(refused("Fusion returned duplicate document identifiers."));
    }
    Ok(documents)
}

/// The most a design's picture may be: Fusion's thumbnails are 256 × 256 PNGs, and one drawn at
/// the size the app asks for is far less.
const FUSION_MAX_THUMBNAIL_BYTES: usize = 1536 * 1024;
const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FusionThumbnail {
    id: String,
    #[serde(deserialize_with = "base64_bytes")]
    png: Vec<u8>,
}

/// A design's thumbnail as the bridge sends it (`GET /v3/documents/{id}/thumbnail`, `{"id",
/// "png"}`, base64), for the design asked for: `id`. A PNG.
pub fn read_fusion_thumbnail(bytes: &[u8], id: &str) -> Result<Vec<u8>, FusionWireError> {
    let thumbnail: FusionThumbnail = shape(bytes)?;
    fits(thumbnail.id == id)?;
    if thumbnail.png.len() > FUSION_MAX_THUMBNAIL_BYTES || !thumbnail.png.starts_with(PNG_SIGNATURE) {
        return Err(refused("Fusion sent a thumbnail that is not a PNG."));
    }
    Ok(thumbnail.png)
}

/// The longest project path a Fusion document keeps for its setups' sends.
pub const FUSION_MAX_PROJECT_PATH: usize = 2048;

/// What the bridge says of a send (`GET /v3/sends/{id}`): a fixture's, or a setup's.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum FusionSendInfo {
    Fixture(FusionFixtureSend),
    Setup(FusionSend),
}

/// A setup sent with Send to OpenSpindle, as the bridge describes it: the setup and its
/// document, and the project its document's sends went to before, if any.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FusionSend {
    pub id: String,
    #[serde(deserialize_with = "trimmed")]
    pub setup_name: String,
    #[serde(deserialize_with = "trimmed")]
    pub document_name: String,
    /// The document's lineage id; None for a document never saved.
    pub document_id: Option<String>,
    /// The setup's id in its document, which saving and reloading keep; None for several setups.
    pub setup_id: Option<i64>,
    /// The project file the document's setups were last sent to; None before the first send.
    pub project: Option<String>,
    /// When the send expires, ms since the epoch.
    pub expires_at: u64,
    /// The NC programs of a send of several, in order, each with its setup: a setup's, or one
    /// per tool of a setup the add-in posts so (`setup_name` then says how many setups); the
    /// add-in leaves it out for a send of one.
    #[serde(default)]
    pub setups: Vec<FusionSentSetup>,
}

/// One NC program of a send of several: its setup's name and id in its document.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FusionSentSetup {
    #[serde(deserialize_with = "trimmed")]
    pub name: String,
    pub setup_id: i64,
}

/// A fixture sent with Send Fixture to OpenSpindle, as the bridge describes it (its `kind`
/// "fixture"): its name and its design.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FusionFixtureSend {
    pub id: String,
    pub kind: SendKind,
    #[serde(deserialize_with = "trimmed")]
    pub fixture_name: String,
    #[serde(deserialize_with = "trimmed")]
    pub document_name: String,
    /// The document's lineage id; None for a document never saved.
    pub document_id: Option<String>,
    /// When the send expires, ms since the epoch.
    pub expires_at: u64,
}

/// The most setups one send has.
pub const FUSION_MAX_SEND_SETUPS: usize = 64;

impl FusionSend {
    fn fits(&self) -> bool {
        let project = self.project.as_deref().is_none_or(|path| {
            (1..=FUSION_MAX_PROJECT_PATH).contains(&utf16_length(path))
                && !has_control_character(path)
                && path.to_lowercase().ends_with(".stpnc")
        });
        is_uuid(&self.id)
            && validate_text(&self.setup_name).is_ok()
            && validate_text(&self.document_name).is_ok()
            && self.document_id.as_deref().is_none_or(is_document_id)
            && self.setup_id.is_none_or(|id| id >= 0)
            && project
            && self.expires_at > 0
            && (self.setups.is_empty() || (2..=FUSION_MAX_SEND_SETUPS).contains(&self.setups.len()))
            && self.setups.iter().all(|setup| validate_text(&setup.name).is_ok() && setup.setup_id >= 0)
    }
}

impl FusionFixtureSend {
    fn fits(&self) -> bool {
        validate_text(&self.fixture_name).is_ok()
            && validate_text(&self.document_name).is_ok()
            && self.document_id.as_deref().is_none_or(is_document_id)
            && self.expires_at > 0
    }
}

impl FusionSendInfo {
    pub fn id(&self) -> &str {
        match self {
            Self::Fixture(send) => &send.id,
            Self::Setup(send) => &send.id,
        }
    }

    /// When the send expires, ms since the epoch.
    pub fn expires_at(&self) -> u64 {
        match self {
            Self::Fixture(send) => send.expires_at,
            Self::Setup(send) => send.expires_at,
        }
    }
}

/// What the bridge says of a send, as the one asked for: `id`.
pub fn read_fusion_send(bytes: &[u8], id: &str) -> Result<FusionSendInfo, FusionWireError> {
    let send: FusionSendInfo = shape(bytes)?;
    let fit = match &send {
        FusionSendInfo::Fixture(fixture) => fixture.fits(),
        FusionSendInfo::Setup(setup) => setup.fits(),
    };
    fits(send.id() == id && fit)?;
    Ok(send)
}

/// A frame as the add-in sends it (`{"origin", "axes"}`): its origin in millimetres and its X, Y
/// and Z axes.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FusionFrame {
    pub origin: [f64; 3],
    pub axes: [[f64; 3]; 3],
}

impl FusionFrame {
    const IDENTITY: Self =
        Self { origin: [0.0; 3], axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]] };

    fn fits(&self) -> bool {
        std::iter::once(&self.origin).chain(&self.axes).all(within)
    }
}

/// Three numbers within the setup's ±10 m.
fn within(point: &[f64; 3]) -> bool {
    point.iter().all(|value| value.is_finite() && value.abs() <= 10_000.0)
}

/// A length or an angle within ±10 000 (mm or degrees).
fn within_number(value: Option<f64>) -> bool {
    value.is_none_or(|value| value.is_finite() && value.abs() <= 10_000.0)
}

/// A direction the add-in sends: three numbers of length 1, to its rounding.
fn is_axis(axis: &[f64; 3]) -> bool {
    within(axis) && (axis.iter().map(|value| value * value).sum::<f64>().sqrt() - 1.0).abs() < 1e-6
}

/// A setup's part as the add-in sends it (a send's `part`):
/// its design as a tree of nodes in the design's own coordinates (millimetres), the root the
/// design's own component and its nodes the occurrences the setup's models are or are in, each
/// with the bodies of the models it holds; with it, the design's name and the setup's work
/// coordinate system in the design. No root when the setup has no model.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FusionPart {
    pub id: String,
    /// The add-in leaves it out without a root.
    #[serde(default)]
    pub name: Option<String>,
    /// The add-in leaves it out without a root.
    #[serde(default)]
    pub wcs: Option<FusionFrame>,
    pub root: Option<FusionNode>,
}

/// A body the add-in meshed (`{"name", "positions", "normals", "indices", "color"?, "runs"?}`):
/// its vertices' positions and normals and its triangles' indices (each base64 of little-endian
/// 32-bit values), its appearance's colour (sRGB 0–255) when it has one, and its triangles' runs
/// by colour when its faces' colours differ.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FusionBody {
    pub name: String,
    #[serde(deserialize_with = "floats")]
    pub positions: Vec<f32>,
    #[serde(deserialize_with = "floats")]
    pub normals: Vec<f32>,
    #[serde(deserialize_with = "indices")]
    pub indices: Vec<u32>,
    #[serde(default)]
    pub color: Option<[u8; 3]>,
    #[serde(default)]
    pub runs: Option<Vec<FusionRun>>,
}

/// The next `triangles` of a body's triangles, in `color` or, without one, the body's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FusionRun {
    pub triangles: usize,
    #[serde(default)]
    pub color: Option<[u8; 3]>,
}

impl FusionBody {
    /// As many normals as positions, whole triangles within them, its runs covering them
    /// exactly.
    fn check(&self) -> Result<(), FusionWireError> {
        let (count, triangles) = (self.positions.len() / 3, self.indices.len() / 3);
        let runs = self.runs.as_ref().is_none_or(|runs| {
            runs.iter().all(|run| run.triangles > 0)
                && runs.iter().map(|run| run.triangles).sum::<usize>() == triangles
        });
        let whole = self.positions.len().is_multiple_of(3)
            && self.normals.len() == self.positions.len()
            && self.indices.len().is_multiple_of(3)
            && self.positions.iter().chain(&self.normals).all(|value| value.is_finite())
            && self.indices.iter().all(|index| (*index as usize) < count)
            && runs;
        whole.then_some(()).ok_or_else(|| refused("Fusion sent a mesh that is not whole triangles."))
    }
}

/// A part the bridge sent, as the one asked for: `id`. A part with a root has its work
/// coordinate system, and its tree is as a fixture's is (`check_node`).
pub fn read_fusion_part(bytes: &[u8], id: &str) -> Result<FusionPart, FusionWireError> {
    let part: FusionPart = shape(bytes)?;
    fits(part.id == id)?;
    let Some(root) = &part.root else { return Ok(part) };
    fits(
        part.wcs.as_ref().is_some_and(FusionFrame::fits)
            && root.id.is_none()
            && root.frame == FusionFrame::IDENTITY,
    )?;
    check_node(root, 0, &mut TreeCount::default())?;
    Ok(part)
}

/// The most nodes, named points and joints a sent tree has, how deep it goes, and the most
/// decals a node has and the largest picture one has (the add-in's limits).
const FUSION_MAX_TREE_NODES: usize = 64;
const FUSION_MAX_TREE_DEPTH: usize = 16;
const FUSION_MAX_TREE_POINTS: usize = 64;
const FUSION_MAX_TREE_JOINTS: usize = 32;
const FUSION_MAX_NODE_DECALS: usize = 8;
const FUSION_MAX_DECAL_PICTURE: usize = 8 * 1024 * 1024;

/// A design sent with Send fixture, as the add-in sends its tree (`POST /v3/sends/{id}/tree`,
/// version 2): its name, its document's, its root node, Fusion's joints between its nodes, and
/// the sent component as Fusion exports it to STEP (its own frame, millimetres), whose parts are
/// the nodes' bodies exactly; null where Fusion did not export it, or something of it is hidden.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FusionTreeSend {
    pub id: String,
    #[serde(deserialize_with = "trimmed")]
    pub name: String,
    #[serde(deserialize_with = "trimmed")]
    pub document_name: String,
    pub version: u64,
    pub root: FusionNode,
    pub joints: Vec<FusionJoint>,
    #[serde(deserialize_with = "base64_option")]
    pub step: Option<Vec<u8>>,
}

/// A node of a sent tree: the sent component itself (the root, which has no id) or an occurrence
/// below it (its id among its siblings), where its frame is in its parent's now, whether it is
/// shown, its bodies meshed in its own frame, the decals over them, its points named `os:…` in
/// its own frame, and the nodes below it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FusionNode {
    #[serde(default, deserialize_with = "trimmed_option")]
    pub id: Option<String>,
    #[serde(deserialize_with = "trimmed")]
    pub name: String,
    pub frame: FusionFrame,
    pub visible: bool,
    pub bodies: Vec<FusionBody>,
    /// The add-in leaves it out for a node without decals.
    #[serde(default)]
    pub decals: Vec<FusionDecal>,
    pub points: Vec<FusionPoint>,
    pub children: Vec<FusionNode>,
}

/// A decal the add-in sent (`{"name", "positions", "normals", "indices", "uvs", "mimeType",
/// "image", "opacity"}`): its faces' triangles, a point in the picture per vertex, and its
/// picture.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FusionDecal {
    #[serde(deserialize_with = "trimmed")]
    pub name: String,
    #[serde(deserialize_with = "floats")]
    pub positions: Vec<f32>,
    #[serde(deserialize_with = "floats")]
    pub normals: Vec<f32>,
    #[serde(deserialize_with = "indices")]
    pub indices: Vec<u32>,
    #[serde(deserialize_with = "floats")]
    pub uvs: Vec<f32>,
    pub mime_type: PictureType,
    #[serde(deserialize_with = "base64_bytes")]
    pub image: Vec<u8>,
    pub opacity: f64,
}

/// A decal's picture's type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub enum PictureType {
    #[serde(rename = "image/png")]
    Png,
    #[serde(rename = "image/jpeg")]
    Jpeg,
}

impl PictureType {
    pub fn mime_type(self) -> &'static str {
        match self {
            Self::Png => "image/png",
            Self::Jpeg => "image/jpeg",
        }
    }
}

impl FusionDecal {
    fn fits(&self) -> bool {
        let count = self.positions.len() / 3;
        validate_text(&self.name).is_ok()
            && self.positions.len().is_multiple_of(3)
            && self.normals.len() == self.positions.len()
            && self.uvs.len() == count * 2
            && !self.indices.is_empty()
            && self.indices.len().is_multiple_of(3)
            && self.positions.iter().chain(&self.normals).chain(&self.uvs).all(|value| value.is_finite())
            && self.indices.iter().all(|index| (*index as usize) < count)
            && !self.image.is_empty()
            && self.image.len() <= FUSION_MAX_DECAL_PICTURE
            && (0.0..=1.0).contains(&self.opacity)
    }
}

/// A point named `os:…` of a node (`{"name", "at", "source", "feature"?, "axis"?,
/// "axisSource"?}`): where it is in the node's own frame, what in Fusion it is, and, where the
/// geometry it was made of says them, the hole, pin or slot it is and its direction.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FusionPoint {
    #[serde(deserialize_with = "trimmed")]
    pub name: String,
    pub at: [f64; 3],
    pub source: String,
    #[serde(default)]
    pub feature: Option<FusionFeature>,
    #[serde(default)]
    pub axis: Option<[f64; 3]>,
    #[serde(default)]
    pub axis_source: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FusionFeature {
    Hole,
    Pin,
    Slot,
}

impl FusionPoint {
    fn fits(&self) -> bool {
        validate_text(&self.name).is_ok() && within(&self.at) && self.axis.as_ref().is_none_or(is_axis)
    }
}

/// One of Fusion's joints between two nodes of a sent tree (`{"name", "kind", "motion"?, "one",
/// "two", "oneGrounded", "twoGrounded", "axisOne"?, "axisTwo"?, "min"?, "max"?, "value"?}`): its
/// nodes by their paths from the root (none for the root), and for a slide or a turn its axis in
/// each node's own frame, its limits and how far it is now (millimetres or degrees).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FusionJoint {
    #[serde(deserialize_with = "trimmed")]
    pub name: String,
    pub kind: FusionJointKind,
    /// Fusion's type of a motion OpenSpindle has no joint for.
    #[serde(default)]
    pub motion: Option<String>,
    pub one: Vec<String>,
    pub two: Vec<String>,
    pub one_grounded: bool,
    pub two_grounded: bool,
    #[serde(default)]
    pub axis_one: Option<[f64; 3]>,
    #[serde(default)]
    pub axis_two: Option<[f64; 3]>,
    #[serde(default)]
    pub min: Option<f64>,
    #[serde(default)]
    pub max: Option<f64>,
    #[serde(default)]
    pub value: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FusionJointKind {
    Rigid,
    Prismatic,
    Revolute,
    /// A motion OpenSpindle has no joint for.
    Unsupported,
}

impl FusionJoint {
    fn fits(&self) -> bool {
        validate_text(&self.name).is_ok()
            && [&self.axis_one, &self.axis_two].into_iter().all(|axis| axis.as_ref().is_none_or(is_axis))
            && [self.min, self.max, self.value].into_iter().all(within_number)
    }
}

/// A sent design (a fixture, or a setup's part) that is not what the add-in sends: which of it.
fn invalid_design(what: &str) -> FusionWireError {
    refused(format!("Fusion sent a design whose {what} cannot be read."))
}

/// How many nodes and named points a tree's check has met so far.
#[derive(Default)]
struct TreeCount {
    nodes: usize,
    points: usize,
}

/// A node `depth` below the root, and the nodes below it, as the add-in sends them: within its
/// limits, each child's id unique among its siblings.
fn check_node(node: &FusionNode, depth: usize, count: &mut TreeCount) -> Result<(), FusionWireError> {
    count.nodes += 1;
    let fit = count.nodes <= FUSION_MAX_TREE_NODES
        && depth < FUSION_MAX_TREE_DEPTH
        && validate_text(&node.name).is_ok()
        && node.frame.fits();
    if !fit {
        return Err(invalid_design("parts"));
    }
    node.bodies.iter().try_for_each(FusionBody::check)?;
    if node.decals.len() > FUSION_MAX_NODE_DECALS || !node.decals.iter().all(FusionDecal::fits) {
        return Err(invalid_design("decals"));
    }
    count.points += node.points.len();
    if count.points > FUSION_MAX_TREE_POINTS || !node.points.iter().all(FusionPoint::fits) {
        return Err(invalid_design("points"));
    }
    let ids: Vec<Option<&str>> = node.children.iter().map(|child| child.id.as_deref()).collect();
    let named = ids.iter().all(|id| id.is_some_and(|id| validate_text(id).is_ok()));
    if !named || !unique(ids.into_iter().flatten()) {
        return Err(invalid_design("parts"));
    }
    node.children.iter().try_for_each(|child| check_node(child, depth + 1, count))
}

#[derive(Deserialize)]
struct Versioned {
    version: u64,
}

/// A fixture's tree the bridge sent, as the one asked for (`id`): version 1, its root without an
/// id and where its frame is, within the add-in's limits.
pub fn read_fusion_tree(bytes: &[u8], id: &str) -> Result<FusionTreeSend, FusionWireError> {
    let Versioned { version } = shape(bytes)?;
    if version != 2 {
        return Err(refused(
            "Fusion sent a fixture this version cannot read. Update the OpenSpindle app and Fusion add-in together.",
        ));
    }
    let tree: FusionTreeSend = shape(bytes)?;
    fits(tree.id == id)?;
    if validate_text(&tree.name).is_err() || validate_text(&tree.document_name).is_err() {
        return Err(invalid_design("name"));
    }
    if tree.root.id.is_some() || tree.root.frame != FusionFrame::IDENTITY {
        return Err(invalid_design("root"));
    }
    check_node(&tree.root, 0, &mut TreeCount::default())?;
    if tree.joints.len() > FUSION_MAX_TREE_JOINTS || !tree.joints.iter().all(FusionJoint::fits) {
        return Err(invalid_design("joints"));
    }
    Ok(tree)
}
