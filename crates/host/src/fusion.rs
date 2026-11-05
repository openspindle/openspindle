//! The link with Autodesk Fusion's OpenSpindle Bridge add-in, as transport: accepts loopback pairing
//! offers, keeps the connection, and carries the add-in's answers. What the add-in sends is read
//! by its wire protocol (`openspindle_formats::platform::fusion`), here only as it arrives.
//! The connection's token is kept between app sessions (`FusionCredentials`), as Fusion keeps
//! its pairing; a token Fusion no longer accepts is dropped, and Disconnect forgets it in both.
//!
//! The add-in serves HTTP/1.0 on 127.0.0.1:38764 (integrations/fusion360/OpenSpindleBridge/
//! bridge_server.py) and announces pairing offers by UDP on 127.0.0.1:38765. Nothing here
//! reaches beyond the loopback address.

use std::collections::VecDeque;
use std::net::Ipv4Addr;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use openspindle_formats::platform::fusion::{
    FUSION_MAX_NC_BYTES, FUSION_MAX_PROJECT_PATH, FusionDocumentSummary, FusionFixtureSend, FusionPart,
    FusionProgram, FusionSend, FusionSendInfo, FusionTreeSend, FusionWireError, OfferType, PairingRequest,
    is_document_id, is_token, is_uuid, read_bridge_error, read_fusion_documents, read_fusion_part,
    read_fusion_program, read_fusion_send, read_fusion_thumbnail, read_fusion_tree, read_offer, read_pairing,
    read_token,
};
use openspindle_rpc::{ErrorCode, RpcError};
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpStream, UdpSocket};
use tokio::runtime::Handle;
use tokio::task::AbortHandle;
use tokio_util::sync::CancellationToken;

use crate::fs::now_ms;
use crate::listeners::Listeners;

const BRIDGE_PORT: u16 = 38764;
const DISCOVERY_PORT: u16 = 38765;
const LIST_MAX_BYTES: usize = 256 * 1024;
/// JSON can escape a single byte as six characters (\u0000). The decoded NC has its own cap,
/// FUSION_MAX_NC_BYTES (OPERATION_LIMITS.ncBytes).
const PROGRAM_MAX_WIRE_BYTES: usize = FUSION_MAX_NC_BYTES * 6 + LIST_MAX_BYTES;
/// The add-in sends at most 30 MiB of mesh for a setup's model, base64 in JSON; 32 MiB leaves
/// room.
const MODEL_MAX_WIRE_BYTES: usize = 32 * 1024 * 1024 * 4 / 3 + LIST_MAX_BYTES;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
const POST_TIMEOUT: Duration = Duration::from_secs(125);
/// The add-in walks its active project's folders for up to 60 s: Fusion reads them from its cloud.
const DOCUMENTS_TIMEOUT: Duration = Duration::from_secs(65);
/// A design's thumbnail, base64 in JSON: the add-in sends at most 2 MiB of it, for up to 20 s
/// while Fusion fetches it from its cloud.
const THUMBNAIL_MAX_WIRE_BYTES: usize = 2 * 1024 * 1024 + 4096;
const THUMBNAIL_TIMEOUT: Duration = Duration::from_secs(25);
/// The pixels a side of a design's picture may be, as the add-in draws them.
const PICTURE_SIDES: std::ops::RangeInclusive<u32> = 16..=2048;
const ERROR_MAX_BYTES: usize = 4096;
const PAIRING_LIFETIME_MS: u64 = 120_000;
const OFFER_MAX_BYTES: usize = 1024;
const OFFER_INTERVAL_MS: u64 = 50;
const VERIFY_INTERVAL_MS: u64 = 1000;
const HEADERS_MAX_BYTES: usize = 16 * 1024;

/// What a route the add-in does not have (404) means: an add-in older than this app, which is
/// refused, or for a route an older add-in may lack (the setup's model), nothing (`null`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Missing {
    Refused,
    None,
}

/// Where the connection's token is kept between sessions, such as a file in the data folder.
pub trait FusionCredentials: Send + Sync {
    /// The kept token; None without one, or when it cannot be read.
    fn load(&self) -> Option<String>;
    /// Keeps `token`; false when the system cannot keep it safely, so it lasts this session.
    fn save(&self, token: &str) -> bool;
    fn clear(&self);
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FusionSnapshot {
    pub connected: bool,
    pub request: Option<PairingRequest>,
    pub discovery_error: Option<String>,
    /// A setup sent with Send to OpenSpindle, confirmed by the add-in, until it is taken,
    /// dismissed or expires.
    pub send: Option<FusionSend>,
    /// A send that came while not connected: it is asked for once it connects.
    pub send_waiting: bool,
    /// A design sent with Send Fixture to OpenSpindle, confirmed by the add-in, until it is
    /// taken, dismissed or expires.
    pub fixture_send: Option<FusionFixtureSend>,
}

/// Why a Fusion call did not do what it asked.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FusionError {
    /// Disconnect or quitting ended it. A call dropped before it finishes ends without one.
    #[error("The Fusion request was cancelled.")]
    Cancelled,
    /// What went wrong, in words for the user, and what kind of failure it is.
    #[error("{message}")]
    Failed { failure: FusionFailure, message: String },
}

/// What kind of failure a Fusion call's is, for what a caller does next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FusionFailure {
    /// Not connected, or Fusion or its add-in cannot be reached (or is too old).
    Unavailable,
    /// Another request or connection attempt is in progress, here or in Fusion.
    Busy,
    Timeout,
    /// The code is wrong, or the connection expired: Fusion did not accept it.
    PermissionDenied,
    /// The connection request, the send or the design is no longer there.
    NotFound,
    /// Too many wrong codes, or an answer too large.
    LimitExceeded,
    /// What was asked is not a request Fusion could take (an ill-formed id or code).
    InvalidInput,
    /// Fusion could not do it, or its answer is not what the contract allows.
    Failed,
}

impl From<RpcError> for FusionError {
    fn from(error: RpcError) -> Self {
        let failure = match error.code {
            ErrorCode::Cancelled => return Self::Cancelled,
            ErrorCode::Unavailable => FusionFailure::Unavailable,
            ErrorCode::Busy | ErrorCode::Conflict => FusionFailure::Busy,
            ErrorCode::Timeout => FusionFailure::Timeout,
            ErrorCode::PermissionDenied => FusionFailure::PermissionDenied,
            ErrorCode::NotFound => FusionFailure::NotFound,
            ErrorCode::LimitExceeded => FusionFailure::LimitExceeded,
            ErrorCode::InvalidParams => FusionFailure::InvalidInput,
            ErrorCode::Failed | ErrorCode::Internal => FusionFailure::Failed,
        };
        Self::Failed { failure, message: error.message }
    }
}

/// While a call is under way: what it set to say so is put back however the call ends, its
/// future dropped included.
struct OnEnd<F: FnMut()>(F);

impl<F: FnMut()> Drop for OnEnd<F> {
    fn drop(&mut self) {
        (self.0)();
    }
}

fn is_code(value: &str) -> bool {
    value.len() == 6 && value.bytes().all(|b| b.is_ascii_digit())
}

/// `value` as one route segment: every byte but RFC 3986's unreserved ones percent-encoded.
fn percent_encoded(value: &str) -> String {
    value
        .bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => (byte as char).to_string(),
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

fn error(code: ErrorCode, message: &str) -> RpcError {
    RpcError::new(code, message)
}

fn not_connected() -> RpcError {
    RpcError::unavailable("Click Connect to OpenSpindle in Autodesk Fusion to connect.")
}

/// What the add-in sent, refused by its wire protocol: why, in words for the user. What does not
/// have the payload's shape is logged where it is not.
fn unread(route: &str, refused: FusionWireError) -> RpcError {
    if let FusionWireError::Shape(detail) = &refused {
        log::warn!("Fusion's answer to {route} cannot be read: {detail}");
    }
    error(ErrorCode::Failed, &refused.to_string())
}

fn invalid_response() -> RpcError {
    error(ErrorCode::Failed, openspindle_formats::platform::fusion::INVALID_RESPONSE)
}

/// `read` of what the add-in answered to `route`, off the runtime: what it reads may be tens of
/// megabytes of base64.
async fn read_blocking<T: Send + 'static>(
    route: &str,
    body: Vec<u8>,
    read: impl FnOnce(&[u8]) -> Result<T, FusionWireError> + Send + 'static,
) -> Result<T, RpcError> {
    match tokio::task::spawn_blocking(move || read(&body)).await {
        Ok(read) => read.map_err(|refused| unread(route, refused)),
        Err(stopped) => {
            Err(error(ErrorCode::Internal, &format!("Reading Fusion's answer stopped: {stopped}")))
        }
    }
}

fn response_error(status: u16, pairing: bool, bridge: Option<String>) -> RpcError {
    use ErrorCode::*;
    if pairing {
        match status {
            401 => {
                return error(
                    PermissionDenied,
                    "That code is incorrect. Enter the six-digit code shown in Autodesk Fusion.",
                );
            }
            410 => {
                return error(
                    NotFound,
                    "This connection request has expired. Click Connect to OpenSpindle in Autodesk Fusion again.",
                );
            }
            429 => {
                return error(
                    LimitExceeded,
                    "Too many incorrect codes. Click Connect to OpenSpindle in Autodesk Fusion to get a new code.",
                );
            }
            _ => {}
        }
    }
    let or = |fallback: &str| bridge.clone().unwrap_or_else(|| fallback.to_owned());
    match status {
        401 | 403 => error(
            PermissionDenied,
            "The Fusion connection has expired. Click Connect to OpenSpindle in Autodesk Fusion again.",
        ),
        404 if !pairing => error(
            Unavailable,
            "Update OpenSpindle Bridge from this OpenSpindle app, then restart the add-in in Autodesk Fusion and reconnect.",
        ),
        410 => RpcError::new(
            NotFound,
            or("This setup or design is no longer in Autodesk Fusion. Send it to OpenSpindle again."),
        ),
        409 | 503 if !pairing => RpcError::new(
            Busy,
            or("Fusion is busy. Finish the active command in Autodesk Fusion, then try again."),
        ),
        422 if !pairing => RpcError::new(
            Failed,
            or(
                "Fusion could not post this setup. Check its toolpaths and post configuration in Autodesk Fusion.",
            ),
        ),
        504 if !pairing => RpcError::new(
            Timeout,
            or("Fusion did not finish in time. Check Autodesk Fusion before trying again."),
        ),
        500 if !pairing => RpcError::new(
            Failed,
            or(
                "Fusion could not finish preparing this setup. Check it in Autodesk Fusion before trying again.",
            ),
        ),
        _ => error(
            Unavailable,
            "OpenSpindle Bridge could not complete the request. Check Autodesk Fusion, then try again.",
        ),
    }
}

/// A response as the add-in sends it.
struct Response {
    status: u16,
    json: bool,
    content_length: Option<usize>,
    body: Vec<u8>,
}

fn is_json(content_type: &str) -> bool {
    content_type.split(';').next().unwrap_or("").trim().eq_ignore_ascii_case("application/json")
}

#[derive(Debug)]
enum Failure {
    /// The request did not complete: Fusion is not there, or the connection broke.
    Network,
    TooLarge,
    Invalid,
}

/// One request to the add-in at its fixed address: no redirects, proxy or remote hostname. The
/// body is read only within `max_bytes` (the error limit for a failed status).
async fn exchange(
    port: u16,
    method: &str,
    route: &str,
    token: Option<&str>,
    body: Option<&str>,
    max_bytes: usize,
) -> Result<Response, Failure> {
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await.map_err(|_| Failure::Network)?;
    let mut request =
        format!("{method} {route} HTTP/1.0\r\nHost: 127.0.0.1:{port}\r\nAccept: application/json\r\n");
    if let Some(token) = token {
        request.push_str(&format!("Authorization: Bearer {token}\r\n"));
    }
    if let Some(body) = body {
        request.push_str(&format!("Content-Type: application/json\r\nContent-Length: {}\r\n", body.len()));
    }
    request.push_str("Connection: close\r\n\r\n");
    request.push_str(body.unwrap_or(""));
    stream.write_all(request.as_bytes()).await.map_err(|_| Failure::Network)?;

    let mut received = Vec::new();
    let mut chunk = vec![0u8; 64 * 1024];
    let header_end = loop {
        if let Some(end) = received.windows(4).position(|window| window == b"\r\n\r\n") {
            break end;
        }
        if received.len() > HEADERS_MAX_BYTES {
            return Err(Failure::Invalid);
        }
        let read = stream.read(&mut chunk).await.map_err(|_| Failure::Network)?;
        if read == 0 {
            return Err(Failure::Network);
        }
        received.extend_from_slice(&chunk[..read]);
    };
    let head = std::str::from_utf8(&received[..header_end]).map_err(|_| Failure::Invalid)?;
    let mut lines = head.split("\r\n");
    let status: u16 = lines
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse().ok())
        .ok_or(Failure::Invalid)?;
    let (mut json, mut content_length) = (false, None);
    for line in lines {
        let Some((name, value)) = line.split_once(':') else { continue };
        if name.trim().eq_ignore_ascii_case("content-type") {
            json = is_json(value);
        } else if name.trim().eq_ignore_ascii_case("content-length") {
            content_length = value.trim().parse::<usize>().ok();
        }
    }
    let limit = if status == 200 { max_bytes } else { ERROR_MAX_BYTES };
    if content_length.is_some_and(|length| length > limit) {
        return if status == 200 {
            Err(Failure::TooLarge)
        } else {
            Ok(Response { status, json: false, content_length, body: Vec::new() })
        };
    }
    let mut body = received[header_end + 4..].to_vec();
    loop {
        if body.len() > limit {
            return if status == 200 {
                Err(Failure::TooLarge)
            } else {
                Ok(Response { status, json: false, content_length, body: Vec::new() })
            };
        }
        if content_length.is_some_and(|length| body.len() >= length) {
            break;
        }
        let read = stream.read(&mut chunk).await.map_err(|_| Failure::Network)?;
        if read == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..read]);
    }
    if content_length.is_some_and(|length| body.len() < length) {
        return Err(Failure::Network);
    }
    Ok(Response { status, json, content_length, body })
}

struct State {
    token: Option<String>,
    /// Counts connections and disconnections, so a token read late does not undo one.
    changes: u64,
    session: CancellationToken,
    discovery_error: Option<String>,
    pending: Option<PairingRequest>,
    expiration: Option<AbortHandle>,
    verification: Option<CancellationToken>,
    verifying: Option<PairingRequest>,
    next_offer_at: u64,
    next_verification_at: u64,
    pairing_attempt: Option<CancellationToken>,
    /// Offers dismissed or answered, until they expire; at most 128.
    suppressed: VecDeque<(String, u64)>,
    /// The send confirmed by the add-in, and what clears it when it expires.
    send: Option<FusionSend>,
    send_expiration: Option<AbortHandle>,
    /// A send heard of while not connected, by id, until it expires (ms since the epoch).
    send_waiting: Option<(String, u64)>,
    /// The send being confirmed now.
    send_verifying: Option<String>,
    /// The fixture send confirmed by the add-in, and what clears it when it expires.
    fixture_send: Option<FusionFixtureSend>,
    fixture_expiration: Option<AbortHandle>,
}

pub struct FusionService {
    state: Mutex<State>,
    listeners: Listeners<FusionSnapshot>,
    credentials: Option<Box<dyn FusionCredentials>>,
    lifetime: CancellationToken,
    /// The add-in's one turn for what it does on Fusion's main thread (posting, meshing, sending):
    /// such a request waits for the one before it to end (`program_request`).
    turn: tokio::sync::Mutex<()>,
    warn: Box<dyn Fn(&str) + Send + Sync>,
    /// Where the add-in serves: BRIDGE_PORT, or a test's own server.
    bridge_port: u16,
    /// Where pairing offers come: DISCOVERY_PORT, or a test's own (0 for any free one).
    discovery_port: u16,
    /// The runtime `start` ran on, for what the methods called from elsewhere (a UI thread's
    /// `disconnect`) start in the background.
    runtime: OnceLock<Handle>,
    /// The service itself once started, for what a `&self` call starts in the background (a
    /// send waiting for a pairing).
    this: OnceLock<std::sync::Weak<FusionService>>,
}

impl FusionService {
    pub fn new(
        credentials: Option<Box<dyn FusionCredentials>>,
        warn: impl Fn(&str) + Send + Sync + 'static,
    ) -> Self {
        Self {
            state: Mutex::new(State {
                token: None,
                changes: 0,
                session: CancellationToken::new(),
                discovery_error: None,
                pending: None,
                expiration: None,
                verification: None,
                verifying: None,
                next_offer_at: 0,
                next_verification_at: 0,
                pairing_attempt: None,
                suppressed: VecDeque::new(),
                send: None,
                send_expiration: None,
                send_waiting: None,
                send_verifying: None,
                fixture_send: None,
                fixture_expiration: None,
            }),
            listeners: Listeners::default(),
            credentials,
            lifetime: CancellationToken::new(),
            turn: tokio::sync::Mutex::new(()),
            warn: Box::new(warn),
            bridge_port: BRIDGE_PORT,
            discovery_port: DISCOVERY_PORT,
            runtime: OnceLock::new(),
            this: OnceLock::new(),
        }
    }

    /// The service asking an add-in at another loopback port: a test's own bridge, so a test
    /// never reaches the user's Fusion. Not for the app. Pairing offers come where
    /// `with_discovery_port` says.
    #[doc(hidden)]
    pub fn with_bridge_port(mut self, port: u16) -> Self {
        self.bridge_port = port;
        self
    }

    /// The service listening for pairing offers at another loopback port once `start` runs: 0
    /// for any free one, so a test never takes a real Fusion's offers. Not for the app.
    #[doc(hidden)]
    pub fn with_discovery_port(mut self, port: u16) -> Self {
        self.discovery_port = port;
        self
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Restores the kept token and listens for offers; on the tokio runtime.
    pub fn start(self: &Arc<Self>) {
        let _ = self.runtime.set(Handle::current());
        let _ = self.this.set(Arc::downgrade(self));
        let changes = self.state().changes;
        if let Some(token) = self.credentials.as_ref().and_then(|credentials| credentials.load()) {
            let restored = {
                let mut state = self.state();
                let restored = state.changes == changes && is_token(&token);
                if restored {
                    state.token = Some(token);
                }
                restored
            };
            // Who listened before the start learns it is connected.
            if restored {
                self.emit();
            }
        }
        let service = Arc::clone(self);
        tokio::spawn(async move {
            // Binding only loopback keeps this handshake off the network and out of other computers.
            let socket = match UdpSocket::bind((Ipv4Addr::LOCALHOST, service.discovery_port)).await {
                Ok(socket) => socket,
                Err(_) => {
                    let message = "Cannot listen for Autodesk Fusion connections. Close other OpenSpindle instances, then restart OpenSpindle.";
                    (service.warn)(message);
                    {
                        let mut state = service.state();
                        state.discovery_error = Some(message.into());
                    }
                    service.cancel_verification(false);
                    service.clear_pairing();
                    service.emit();
                    return;
                }
            };
            let mut buffer = vec![0u8; OFFER_MAX_BYTES + 1];
            loop {
                tokio::select! {
                    () = service.lifetime.cancelled() => return,
                    received = socket.recv_from(&mut buffer) => {
                        let Ok((length, sender)) = received else { continue };
                        if sender.ip() == Ipv4Addr::LOCALHOST {
                            service.receive_offer(&buffer[..length]);
                        }
                    }
                }
            }
        });
    }

    pub fn snapshot(&self) -> FusionSnapshot {
        let state = self.state();
        FusionSnapshot {
            connected: state.token.is_some(),
            request: state.pending.clone(),
            discovery_error: state.discovery_error.clone(),
            send: state.send.clone(),
            send_waiting: state.send_waiting.as_ref().is_some_and(|(_, expires_at)| *expires_at > now_ms()),
            fixture_send: state.fixture_send.clone(),
        }
    }

    pub fn subscribe(&self, listener: impl Fn(&FusionSnapshot) + Send + Sync + 'static) -> u64 {
        listener(&self.snapshot());
        self.listeners.add(listener)
    }

    pub fn unsubscribe(&self, id: u64) {
        self.listeners.remove(id);
    }

    fn emit(&self) {
        self.listeners.emit(&self.snapshot());
    }

    fn suppress(state: &mut State, offer: &PairingRequest) {
        state.suppressed.push_back((offer.request_id.clone(), offer.expires_at));
        // Verification starts at most once per second; still bound cancelled-offer storage.
        if state.suppressed.len() > 128 {
            state.suppressed.pop_front();
        }
    }

    fn clear_pairing(&self) {
        let mut state = self.state();
        if let Some(pending) = state.pending.take() {
            Self::suppress(&mut state, &pending);
        }
        if let Some(expiration) = state.expiration.take() {
            expiration.abort();
        }
        if let Some(attempt) = state.pairing_attempt.take() {
            attempt.cancel();
        }
    }

    fn cancel_verification(&self, suppress: bool) {
        let mut state = self.state();
        if suppress && let Some(offer) = state.verifying.clone() {
            Self::suppress(&mut state, &offer);
        }
        if let Some(verification) = state.verification.take() {
            verification.cancel();
        }
        state.verifying = None;
    }

    fn receive_offer(self: &Arc<Self>, message: &[u8]) {
        let now = now_ms();
        let offer = {
            let mut state = self.state();
            if message.len() > OFFER_MAX_BYTES
                || state.verification.is_some()
                || self.lifetime.is_cancelled()
                || now < state.next_offer_at
                || now < state.next_verification_at
            {
                return;
            }
            state.next_offer_at = now + OFFER_INTERVAL_MS;
            // Which kind a send is, the add-in says again when it is asked for.
            let Some(offer) = read_offer(message) else { return };
            let (request_id, expires_at) = (offer.request_id.as_str(), offer.expires_at);
            if offer.offer == OfferType::Send {
                drop(state);
                return self.receive_send(request_id, expires_at);
            }
            state.suppressed.retain(|(_, expiry)| *expiry > now);
            if expires_at <= now
                || expires_at > now + PAIRING_LIFETIME_MS
                || state.suppressed.iter().any(|(id, _)| id == request_id)
                || state.pending.as_ref().is_some_and(|pending| pending.request_id == request_id)
            {
                return;
            }
            state.next_verification_at = now + VERIFY_INTERVAL_MS;
            let offer = PairingRequest { request_id: request_id.into(), expires_at };
            let verification = CancellationToken::new();
            state.verification = Some(verification.clone());
            state.verifying = Some(offer.clone());
            (offer, verification)
        };
        // UDP alone never opens a dialog. Confirm the exact offer at the fixed add-in endpoint.
        let service = Arc::clone(self);
        tokio::spawn(async move { service.verify_offer(offer.0, offer.1).await });
    }

    async fn verify_offer(self: Arc<Self>, offer: PairingRequest, verification: CancellationToken) {
        let confirmed = self
            .request(
                "GET",
                "/v1/pairing",
                OFFER_MAX_BYTES,
                None,
                None,
                REQUEST_TIMEOUT,
                Missing::Refused,
                &verification,
            )
            .await;
        let confirmed = confirmed.ok().flatten().and_then(|body| read_pairing(&body).ok());
        let current = |state: &State| state.verification.as_ref().is_some_and(|token| token == &verification);
        let accepted = {
            let state = self.state();
            confirmed.filter(|confirmed| {
                !verification.is_cancelled()
                    && current(&state)
                    && *confirmed == offer
                    && confirmed.expires_at > now_ms()
                    && !state.suppressed.iter().any(|(id, _)| *id == confirmed.request_id)
            })
        };
        if let Some(confirmed) = accepted {
            self.clear_pairing();
            let service = Arc::clone(&self);
            let expected = confirmed.clone();
            let wait = Duration::from_millis(confirmed.expires_at.saturating_sub(now_ms()));
            let expiration = tokio::spawn(async move {
                tokio::time::sleep(wait).await;
                if service.state().pending.as_ref() != Some(&expected) {
                    return;
                }
                service.clear_pairing();
                service.emit();
            })
            .abort_handle();
            {
                let mut state = self.state();
                state.pending = Some(confirmed);
                state.expiration = Some(expiration);
            }
            self.emit();
        }
        // Offers can be stale or forged. They neither create dialogs nor surface network errors.
        let mut state = self.state();
        if current(&state) {
            state.verification = None;
            state.verifying = None;
        }
    }

    /// Connects with the code Fusion shows for the pending request. Dropping the call stops it.
    pub async fn connect(&self, request_id: &str, code: &str) -> Result<(), FusionError> {
        Ok(self.pair(request_id, code).await?)
    }

    async fn pair(&self, request_id: &str, code: &str) -> Result<(), RpcError> {
        if !is_uuid(request_id) || !is_code(code) {
            return Err(RpcError::invalid_params("Enter the six-digit code shown in Autodesk Fusion."));
        }
        let (pending, attempt) = {
            let mut state = self.state();
            let pending = state
                .pending
                .clone()
                .filter(|pending| pending.request_id == request_id && pending.expires_at > now_ms());
            let Some(pending) = pending else { return Err(response_error(410, true, None)) };
            if state.pairing_attempt.is_some() {
                return Err(RpcError::busy("A Fusion connection attempt is already in progress."));
            }
            let attempt = CancellationToken::new();
            state.pairing_attempt = Some(attempt.clone());
            (pending, attempt)
        };
        // The attempt ends with the call, however it ends.
        let ended = OnEnd(|| {
            let mut state = self.state();
            if state.pairing_attempt.as_ref().is_some_and(|current| current == &attempt) {
                state.pairing_attempt = None;
            }
        });
        let body = json!({ "requestId": request_id, "code": code }).to_string();
        let result = self
            .request(
                "POST",
                "/v1/pairing",
                OFFER_MAX_BYTES,
                None,
                Some(&body),
                REQUEST_TIMEOUT,
                Missing::Refused,
                &attempt,
            )
            .await;
        let outcome = (|| {
            let body = result?.ok_or_else(invalid_response)?;
            let token = read_token(&body).map_err(|refused| unread("/v1/pairing", refused))?;
            let mut state = self.state();
            if attempt.is_cancelled() || state.pending.as_ref() != Some(&pending) {
                return Err(error(ErrorCode::Cancelled, "The Fusion connection was cancelled."));
            }
            if pending.expires_at <= now_ms() {
                return Err(response_error(410, true, None));
            }
            // A failed replacement pairing leaves the previous connection usable.
            let previous = state.token.replace(token.clone());
            state.changes += 1;
            Ok((token, previous))
        })();
        drop(ended);
        match outcome {
            Ok((token, previous)) => {
                self.clear_pairing();
                self.emit();
                if let Some(credentials) = &self.credentials
                    && !credentials.save(&token)
                {
                    (self.warn)(
                        "The Fusion connection lasts for this session only: the system cannot keep it safely.",
                    );
                }
                if let Some(previous) = previous.filter(|previous| *previous != token) {
                    self.revoke(previous);
                }
                self.ask_waiting_send();
                Ok(())
            }
            Err(error) => {
                let expired = matches!(error.code, ErrorCode::NotFound | ErrorCode::LimitExceeded);
                if expired && self.state().pending.as_ref() == Some(&pending) {
                    self.clear_pairing();
                    self.emit();
                }
                Err(error)
            }
        }
    }

    pub fn dismiss_pairing(&self, request_id: &str) {
        if self.state().pending.as_ref().map(|pending| pending.request_id.as_str()) != Some(request_id) {
            return;
        }
        self.cancel_verification(false);
        self.clear_pairing();
        self.emit();
    }

    /// The designs in Fusion's active project, open in Fusion or not (`GET /v3/documents`).
    /// Dropping the call stops it.
    pub async fn documents(&self) -> Result<Vec<FusionDocumentSummary>, FusionError> {
        let route = "/v3/documents";
        let body = self.program_request(route, LIST_MAX_BYTES, None, DOCUMENTS_TIMEOUT).await?;
        Ok(read_fusion_documents(&body).map_err(|refused| unread(route, refused))?)
    }

    /// Asks the add-in to send a setup of a design again (`POST
    /// /v3/documents/{id}/setups/{setup}/send`), as its Send to OpenSpindle does: the send then
    /// comes as any other. Dropping the call stops it.
    pub async fn send_setup(&self, id: &str, setup: i64) -> Result<(), FusionError> {
        if !is_document_id(id) {
            return Err(RpcError::invalid_params("Choose a Fusion design to send a setup of.").into());
        }
        let route = format!("/v3/documents/{}/setups/{setup}/send", percent_encoded(id));
        self.program_request(&route, LIST_MAX_BYTES, Some("{}"), POST_TIMEOUT).await?;
        Ok(())
    }

    /// Asks the add-in to send every setup of a design with toolpaths
    /// (`POST /v3/documents/{id}/send`), as its Send to OpenSpindle does with none selected,
    /// opening the design in Fusion first when it is not open: the send then comes as any other.
    /// The add-in refuses a design without a setup with toolpaths. Dropping the call stops it.
    pub async fn send_document(&self, id: &str) -> Result<(), FusionError> {
        if !is_document_id(id) {
            return Err(RpcError::invalid_params("Choose a Fusion design to send the setups of.").into());
        }
        let route = format!("/v3/documents/{}/send", percent_encoded(id));
        self.program_request(&route, LIST_MAX_BYTES, Some("{}"), POST_TIMEOUT).await?;
        Ok(())
    }

    /// A design's picture (`GET /v3/documents/{id}/thumbnail?width=…&height=…`): its PNG,
    /// drawn in Fusion at `size` pixels when the design is open
    /// there, else its stored thumbnail; None when the design has none, or the add-in cannot send
    /// one (an older add-in). It takes no turn from the other requests, so a send never
    /// waits on it. Dropping the call stops it.
    pub async fn thumbnail(&self, id: &str, size: [u32; 2]) -> Result<Option<Vec<u8>>, FusionError> {
        if !is_document_id(id) {
            return Err(RpcError::invalid_params("Choose a Fusion design.").into());
        }
        if !size.iter().all(|side| PICTURE_SIDES.contains(side)) {
            return Err(RpcError::invalid_params("Choose a picture size the add-in draws.").into());
        }
        let [width, height] = size;
        let route = format!("/v3/documents/{}/thumbnail?width={width}&height={height}", percent_encoded(id));
        let caller = CancellationToken::new();
        let answer = self
            .authorized_request(
                &route,
                THUMBNAIL_MAX_WIRE_BYTES,
                None,
                THUMBNAIL_TIMEOUT,
                Missing::None,
                &caller,
            )
            .await?;
        let Some(body) = answer else { return Ok(None) };
        Ok(Some(read_fusion_thumbnail(&body, id).map_err(|refused| unread(&route, refused))?))
    }

    /// A send announced: asked for at once when connected, else once connected.
    fn receive_send(&self, request_id: &str, expires_at: u64) {
        let now = now_ms();
        let expires_at = expires_at.min(now + PAIRING_LIFETIME_MS);
        let token = {
            let mut state = self.state();
            state.suppressed.retain(|(_, expiry)| *expiry > now);
            if expires_at <= now
                || self.lifetime.is_cancelled()
                || state.suppressed.iter().any(|(id, _)| id == request_id)
                || state.send.as_ref().is_some_and(|send| send.id == request_id)
                || state.fixture_send.as_ref().is_some_and(|send| send.id == request_id)
                || state.send_verifying.as_deref() == Some(request_id)
            {
                return;
            }
            match state.token.clone() {
                Some(token) => {
                    state.send_verifying = Some(request_id.to_owned());
                    token
                }
                None => {
                    let waiting = state.send_waiting.as_ref().map(|(id, _)| id.as_str());
                    if waiting != Some(request_id) {
                        state.send_waiting = Some((request_id.to_owned(), expires_at));
                        drop(state);
                        self.emit();
                    }
                    return;
                }
            }
        };
        // Asked for on the service's runtime; a service not started yet keeps it waiting.
        let started = self.runtime.get().cloned().zip(self.this.get().and_then(std::sync::Weak::upgrade));
        let Some((runtime, service)) = started else {
            let mut state = self.state();
            state.send_verifying = None;
            state.send_waiting = Some((request_id.to_owned(), expires_at));
            return;
        };
        let id = request_id.to_owned();
        runtime.spawn(async move { service.verify_send(id, token).await });
    }

    /// After connecting: the send that came while not connected, if it has not expired.
    fn ask_waiting_send(&self) {
        let waiting = self.state().send_waiting.take();
        if let Some((id, expires_at)) = waiting.filter(|(_, expires_at)| *expires_at > now_ms()) {
            self.receive_send(&id, expires_at);
        }
        self.emit();
    }

    /// What the add-in says of a send (`GET /v3/sends/{id}`), confirmed: only a paired app learns
    /// of it, and nothing an offer or a link says is taken on trust. Dropping the call stops it.
    pub async fn send_info(&self, id: &str) -> Result<FusionSend, FusionError> {
        let (token, session) = {
            let state = self.state();
            let Some(token) = state.token.clone() else {
                return Err(RpcError::unavailable(
                    "Click Connect to OpenSpindle in Autodesk Fusion to connect.",
                )
                .into());
            };
            (token, state.session.clone())
        };
        Ok(self.asked_send(id, &token, &session).await?)
    }

    async fn asked_send(
        &self,
        id: &str,
        token: &str,
        session: &CancellationToken,
    ) -> Result<FusionSend, RpcError> {
        match self.asked_offer(id, token, session).await? {
            FusionSendInfo::Setup(send) => Ok(send),
            FusionSendInfo::Fixture(_) => Err(error(
                ErrorCode::InvalidParams,
                "This send from Autodesk Fusion is a fixture, not a setup.",
            )),
        }
    }

    /// A send as the add-in describes it, a setup's or a fixture's, unexpired.
    async fn asked_offer(
        &self,
        id: &str,
        token: &str,
        session: &CancellationToken,
    ) -> Result<FusionSendInfo, RpcError> {
        if !is_uuid(id) {
            return Err(RpcError::invalid_params("Send the setup from Autodesk Fusion again."));
        }
        let route = format!("/v3/sends/{id}");
        let body = self
            .request(
                "GET",
                &route,
                OFFER_MAX_BYTES * 4,
                Some(token),
                None,
                REQUEST_TIMEOUT,
                Missing::Refused,
                session,
            )
            .await?
            .ok_or_else(invalid_response)?;
        let offered = read_fusion_send(&body, id).map_err(|refused| unread(&route, refused))?;
        if offered.expires_at() <= now_ms() {
            return Err(error(ErrorCode::NotFound, "The send from Fusion expired."));
        }
        Ok(offered)
    }

    /// A send heard by UDP, confirmed with the add-in, into the snapshot.
    async fn verify_send(self: Arc<Self>, id: String, token: String) {
        let session = self.state().session.clone();
        let offered = self.asked_offer(&id, &token, &session).await.ok();
        let mut state = self.state();
        if state.send_verifying.as_deref() == Some(id.as_str()) {
            state.send_verifying = None;
        }
        let send = match offered {
            Some(FusionSendInfo::Setup(send)) => Some(send),
            Some(FusionSendInfo::Fixture(fixture)) => {
                drop(state);
                return self.offer_fixture(fixture, &session);
            }
            None => None,
        };
        let Some(send) = send.filter(|send| send.expires_at > now_ms() && !session.is_cancelled()) else {
            return;
        };
        if let Some(expiration) = state.send_expiration.take() {
            expiration.abort();
        }
        let wait = Duration::from_millis(send.expires_at.saturating_sub(now_ms()));
        let (service, expected) = (Arc::clone(&self), send.id.clone());
        state.send_expiration = Some(
            tokio::spawn(async move {
                tokio::time::sleep(wait).await;
                let expired = {
                    let mut state = service.state();
                    let current = state.send.as_ref().is_some_and(|send| send.id == expected);
                    if current {
                        state.send = None;
                    }
                    current
                };
                if expired {
                    service.emit();
                }
            })
            .abort_handle(),
        );
        state.send = Some(send);
        drop(state);
        self.emit();
    }

    /// A fixture send the add-in confirmed, into the snapshot until it expires.
    fn offer_fixture(self: &Arc<Self>, fixture: FusionFixtureSend, session: &CancellationToken) {
        if fixture.expires_at <= now_ms() || session.is_cancelled() {
            return;
        }
        let mut state = self.state();
        if let Some(expiration) = state.fixture_expiration.take() {
            expiration.abort();
        }
        let wait = Duration::from_millis(fixture.expires_at.saturating_sub(now_ms()));
        let (service, expected) = (Arc::clone(self), fixture.id.clone());
        state.fixture_expiration = Some(
            tokio::spawn(async move {
                tokio::time::sleep(wait).await;
                let expired = service.state().fixture_send.take_if(|send| send.id == expected).is_some();
                if expired {
                    service.emit();
                }
            })
            .abort_handle(),
        );
        state.fixture_send = Some(fixture);
        drop(state);
        self.emit();
    }

    /// Done with a send, taken or declined: it leaves the snapshot and is not asked for again.
    pub fn dismiss_send(&self, id: &str) {
        let mut state = self.state();
        let (request_id, expires_at, expiration) = match state.send.take_if(|send| send.id == id) {
            Some(send) => (send.id, send.expires_at, state.send_expiration.take()),
            None => match state.fixture_send.take_if(|send| send.id == id) {
                Some(send) => (send.id, send.expires_at, state.fixture_expiration.take()),
                None => return,
            },
        };
        Self::suppress(&mut state, &PairingRequest { request_id, expires_at });
        if let Some(expiration) = expiration {
            expiration.abort();
        }
        drop(state);
        self.emit();
    }

    /// The sent fixture as a tree (`POST /v3/sends/{id}/tree`): its root and the occurrences
    /// below it, each with its frame in its parent, its bodies meshed in its own frame
    /// (millimetres, Z up) and its points named `os:…`, and its joints. Dropping the call stops
    /// it.
    pub async fn send_tree(&self, id: &str) -> Result<FusionTreeSend, FusionError> {
        let route = self.send_route(id, "tree")?;
        let body = self.program_request(&route, MODEL_MAX_WIRE_BYTES, Some("{}"), POST_TIMEOUT).await?;
        let id = id.to_owned();
        Ok(read_blocking(&route, body, move |body| read_fusion_tree(body, &id)).await?)
    }

    /// The sent setup's NC (setup `setup` of a send of several), posted with the Z1 post as one
    /// program of all its toolpaths, named and identified as the setup.
    /// Dropping the call stops it.
    pub async fn send_program(&self, id: &str, setup: usize) -> Result<FusionProgram, FusionError> {
        let route = self.send_route(id, "post")?;
        let body = self
            .program_request(&route, PROGRAM_MAX_WIRE_BYTES, Some(&send_setup_body(setup)), POST_TIMEOUT)
            .await?;
        let id = id.to_owned();
        Ok(read_blocking(&route, body, move |body| read_fusion_program(body, &id)).await?)
    }

    /// The sent setup's part (setup `setup` of a send of several), meshed in the design's
    /// coordinates.
    /// Dropping the call stops it.
    pub async fn send_part(&self, id: &str, setup: usize) -> Result<FusionPart, FusionError> {
        let route = self.send_route(id, "part")?;
        let body = self
            .program_request(&route, MODEL_MAX_WIRE_BYTES, Some(&send_setup_body(setup)), POST_TIMEOUT)
            .await?;
        let id = id.to_owned();
        Ok(read_blocking(&route, body, move |body| read_fusion_part(body, &id)).await?)
    }

    /// Keeps the project the send went to in its Fusion document: its setups' next sends open or
    /// update it. The document is then modified in Fusion, to be saved there.
    pub async fn link_send(&self, id: &str, project: &str) -> Result<(), FusionError> {
        let route = self.send_route(id, "link")?;
        if project.is_empty() || project.encode_utf16().count() > FUSION_MAX_PROJECT_PATH {
            return Err(RpcError::invalid_params("The project's path is too long to keep in Fusion.").into());
        }
        let body = json!({ "path": project }).to_string();
        self.program_request(&route, ERROR_MAX_BYTES, Some(&body), REQUEST_TIMEOUT).await?;
        Ok(())
    }

    /// A send's route, `/v3/sends/{id}/{action}`, for a well-formed id.
    fn send_route(&self, id: &str, action: &str) -> Result<String, FusionError> {
        if !is_uuid(id) {
            return Err(RpcError::invalid_params("Send the setup from Autodesk Fusion again.").into());
        }
        Ok(format!("/v3/sends/{id}/{action}"))
    }

    /// Forgets the connection, here and in Fusion when it is running.
    pub fn disconnect(&self) {
        let token = {
            let mut state = self.state();
            state.changes += 1;
            std::mem::replace(&mut state.session, CancellationToken::new()).cancel();
            state.send = None;
            state.send_waiting = None;
            state.fixture_send = None;
            if let Some(expiration) = state.send_expiration.take() {
                expiration.abort();
            }
            if let Some(expiration) = state.fixture_expiration.take() {
                expiration.abort();
            }
            state.token.take()
        };
        self.cancel_verification(true);
        self.clear_pairing();
        self.emit();
        if let Some(credentials) = &self.credentials {
            credentials.clear();
        }
        if let Some(token) = token {
            self.revoke(token);
        }
    }

    /// Stops for quitting: the connection stays kept for the next session.
    pub fn dispose(&self) {
        self.lifetime.cancel();
        self.state().session.cancel();
        self.cancel_verification(true);
        self.clear_pairing();
    }

    /// Drops a token Fusion no longer accepts, such as one it forgot.
    fn drop_token(&self, token: &str) {
        {
            let mut state = self.state();
            if state.token.as_deref() != Some(token) {
                return;
            }
            state.token = None;
            state.changes += 1;
        }
        self.emit();
        if let Some(credentials) = &self.credentials {
            credentials.clear();
        }
    }

    /// Asks Fusion to forget `token`, in the background on the service's runtime; called from any
    /// thread. Fusion may be closed: it keeps only its newest pairings, so without a runtime to
    /// ask from (a service never started) the token is only forgotten here.
    fn revoke(&self, token: String) {
        let Some(runtime) = self.runtime.get().cloned().or_else(|| Handle::try_current().ok()) else {
            return;
        };
        let (lifetime, port) = (self.lifetime.clone(), self.bridge_port);
        runtime.spawn(async move {
            tokio::select! {
                () = lifetime.cancelled() => {}
                _ = tokio::time::timeout(REQUEST_TIMEOUT, exchange(port, "DELETE", "/v1/pairing", Some(&token), None, ERROR_MAX_BYTES)) => {}
            }
        });
    }

    /// A request of the add-in's one at a time (it posts and meshes on Fusion's main thread),
    /// after the one before it has ended: what it answered. A send asked of the add-in (Send
    /// Again, a design's setups) comes while its own request is still ending, and its import's
    /// first post waits for it. Dropping the call while it waits leaves the turn to the next.
    async fn program_request(
        &self,
        route: &str,
        max_bytes: usize,
        body: Option<&str>,
        timeout: Duration,
    ) -> Result<Vec<u8>, RpcError> {
        if self.state().token.is_none() {
            return Err(not_connected());
        }
        let turn = self.turn.lock().await;
        let caller = CancellationToken::new();
        let result =
            self.authorized_request(route, max_bytes, body, timeout, Missing::Refused, &caller).await;
        drop(turn);
        result?.ok_or_else(invalid_response)
    }

    /// A request with the connection's token, ended by Disconnect or `caller`; a token Fusion no
    /// longer accepts is dropped.
    #[allow(clippy::too_many_arguments)]
    async fn authorized_request(
        &self,
        route: &str,
        max_bytes: usize,
        body: Option<&str>,
        timeout: Duration,
        missing: Missing,
        caller: &CancellationToken,
    ) -> Result<Option<Vec<u8>>, RpcError> {
        let (token, session) = {
            let state = self.state();
            let Some(token) = state.token.clone() else { return Err(not_connected()) };
            (token, state.session.clone())
        };
        let cancel = CancellationToken::new();
        let stop = cancel.clone();
        let (session, caller) = (session.clone(), caller.clone());
        let watcher = tokio::spawn(async move {
            tokio::select! {
                () = session.cancelled() => {}
                () = caller.cancelled() => {}
            }
            stop.cancel();
        })
        .abort_handle();
        let watching = OnEnd(|| watcher.abort());
        let method = if body.is_some() { "POST" } else { "GET" };
        let result =
            self.request(method, route, max_bytes, Some(&token), body, timeout, missing, &cancel).await;
        drop(watching);
        // Fusion no longer accepts the token: connecting again is the way back.
        if let Err(error) = &result
            && error.code == ErrorCode::PermissionDenied
        {
            self.drop_token(&token);
        }
        result
    }

    #[allow(clippy::too_many_arguments)]
    async fn request(
        &self,
        method: &str,
        route: &str,
        max_bytes: usize,
        token: Option<&str>,
        body: Option<&str>,
        timeout: Duration,
        missing: Missing,
        caller: &CancellationToken,
    ) -> Result<Option<Vec<u8>>, RpcError> {
        let cancelled = || error(ErrorCode::Cancelled, "The Fusion request was cancelled.");
        let response = tokio::select! {
            () = self.lifetime.cancelled() => return Err(cancelled()),
            () = caller.cancelled() => return Err(cancelled()),
            response = tokio::time::timeout(timeout, exchange(self.bridge_port, method, route, token, body, max_bytes)) => match response {
                Err(_) => return Err(error(
                    ErrorCode::Timeout,
                    "Fusion did not respond in time. Check that OpenSpindle Bridge is running and retry.",
                )),
                Ok(response) => response,
            },
        };
        let response = match response {
            Ok(response) => response,
            Err(Failure::TooLarge) => {
                return Err(error(ErrorCode::LimitExceeded, "The Fusion response is too large."));
            }
            Err(Failure::Invalid) => return Err(invalid_response()),
            // Network errors are not forwarded or logged: they can include request headers.
            Err(Failure::Network) => {
                return Err(RpcError::unavailable(
                    "Cannot reach Fusion. Open Fusion and start the OpenSpindle Bridge add-in.",
                ));
            }
        };
        if response.status == 404 && missing == Missing::None {
            return Ok(None);
        }
        if response.status != 200 {
            let bridge = response.json.then(|| read_bridge_error(&response.body)).flatten();
            return Err(response_error(response.status, route == "/v1/pairing", bridge));
        }
        if !response.json || response.content_length.is_some_and(|length| length > max_bytes) {
            return Err(invalid_response());
        }
        Ok(Some(response.body))
    }
}

/// What asks for setup `setup` of a send: an empty object for its first, which an add-in that
/// sends one setup at a time also reads.
fn send_setup_body(setup: usize) -> String {
    match setup {
        0 => "{}".to_owned(),
        setup => json!({ "setup": setup }).to_string(),
    }
}
