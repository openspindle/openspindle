//! The machine's camera stream: a WebSocket that sends one JPEG per binary message
//! after "start_stream", as the Z1 serves it at the URL its firmware adapter names
//! (`ws://<host>:82/ws_video`). Each picture is decoded to RGBA off the async threads and handed
//! out latest-wins.
//!
//! A stream that breaks off (closed, no picture for 15 s, a picture over 4 MiB or one that does
//! not decode) turns the pictures to None and is opened again every 2 s, by one loop, while it is
//! asked for. The core stops the port as soon as it is no longer asked for: the user's Stop, a
//! disconnect, another device, another page or a minimized picture-in-picture (`sync_camera`), and
//! stopping ends the loop at once. A failed stream stays failed after a break until the
//! user retries.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine;
use openspindle_ports::{BoxFuture, CameraError, CameraFrame, CameraPort, Millis};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;
use zune_jpeg::JpegDecoder;
use zune_jpeg::zune_core::bytestream::ZCursor;
use zune_jpeg::zune_core::colorspace::ColorSpace;
use zune_jpeg::zune_core::options::DecoderOptions;

/// The largest picture the stream may send.
const MAX_FRAME_BYTES: usize = 4 * 1024 * 1024;
/// How long opening the stream may take: connecting, the upgrade and the first picture's
/// request.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(8);
/// How long the stream may go without a picture before it counts as broken off.
const FRAME_TIMEOUT: Duration = Duration::from_secs(15);
/// How long to wait before opening a broken-off stream again.
const REOPEN_DELAY: Duration = Duration::from_secs(2);
/// The most the upgrade's response headers may hold.
const MAX_HEADER_BYTES: usize = 8 * 1024;

#[derive(Debug)]
pub struct MachineCamera {
    frames: Arc<watch::Sender<Option<Arc<CameraFrame>>>>,
    /// The stream in force; cancelling it closes the stream.
    stream: Mutex<Option<CancellationToken>>,
}

impl Default for MachineCamera {
    fn default() -> Self {
        Self { frames: Arc::new(watch::channel(None).0), stream: Mutex::new(None) }
    }
}

impl MachineCamera {
    /// Closes the stream in force, if any, and puts `next` in its place.
    fn replace(&self, next: Option<CancellationToken>) {
        let mut stream = self.stream.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(previous) = std::mem::replace(&mut *stream, next) {
            previous.cancel();
        }
    }
}

impl Drop for MachineCamera {
    fn drop(&mut self) {
        self.replace(None);
    }
}

impl CameraPort for MachineCamera {
    fn frames(&self) -> watch::Receiver<Option<Arc<CameraFrame>>> {
        self.frames.subscribe()
    }

    fn start(&self, url: String) -> BoxFuture<'_, Result<(), CameraError>> {
        Box::pin(async move {
            let address = Address::of(&url)?;
            let token = CancellationToken::new();
            self.replace(Some(token.clone()));
            self.frames.send_replace(None);
            let socket = tokio::select! {
                () = token.cancelled() => return Ok(()),
                opened = tokio::time::timeout(CONNECT_TIMEOUT, Socket::open(&address)) => match opened {
                    Ok(Ok(socket)) => socket,
                    Ok(Err(error)) => return Err(failed(&token, error)),
                    Err(_) => return Err(failed(&token, "the camera did not answer in time".to_owned())),
                },
            };
            tokio::spawn(stream(socket, address, Arc::clone(&self.frames), token));
            Ok(())
        })
    }

    fn stop(&self) {
        self.replace(None);
        self.frames.send_replace(None);
    }
}

/// The open that failed, as the port says it; the stream it was is closed.
fn failed(token: &CancellationToken, error: String) -> CameraError {
    token.cancel();
    CameraError::Stream(error)
}

/// Reads pictures until the stream is closed, opening it again whenever it breaks off.
async fn stream(
    mut socket: Socket,
    address: Address,
    frames: Arc<watch::Sender<Option<Arc<CameraFrame>>>>,
    token: CancellationToken,
) {
    loop {
        let broke = tokio::select! {
            () = token.cancelled() => return,
            broke = pictures(&mut socket, &frames, &token) => broke,
        };
        log::warn!("The camera stream broke off: {broke}");
        // Closed now, not when it is opened again.
        drop(socket);
        if !token.is_cancelled() {
            frames.send_replace(None);
        }
        socket = loop {
            tokio::select! {
                () = token.cancelled() => return,
                () = tokio::time::sleep(REOPEN_DELAY) => {}
            }
            match tokio::time::timeout(CONNECT_TIMEOUT, Socket::open(&address)).await {
                Ok(Ok(socket)) => break socket,
                Ok(Err(error)) => log::warn!("The camera stream did not open again: {error}"),
                Err(_) => log::warn!("The camera stream did not open again in time"),
            }
        };
    }
}

/// Hands out each picture the stream sends, decoded, until it breaks off; why it did.
async fn pictures(
    socket: &mut Socket,
    frames: &watch::Sender<Option<Arc<CameraFrame>>>,
    token: &CancellationToken,
) -> String {
    loop {
        let jpeg = match tokio::time::timeout(FRAME_TIMEOUT, socket.binary()).await {
            Ok(Ok(jpeg)) => jpeg,
            Ok(Err(error)) => return error,
            Err(_) => return "no picture came in time".to_owned(),
        };
        if !is_jpeg(&jpeg) {
            return "it sent something other than a JPEG picture".to_owned();
        }
        let at = now_ms();
        let Ok(frame) = tokio::task::spawn_blocking(move || decode(&jpeg, at)).await else {
            return "decoding a picture stopped".to_owned();
        };
        let Some(frame) = frame else {
            return "a picture could not be decoded".to_owned();
        };
        // A stop while decoding: the picture is no longer wanted.
        if token.is_cancelled() {
            return "stopped".to_owned();
        }
        frames.send_replace(Some(Arc::new(frame)));
    }
}

fn is_jpeg(bytes: &[u8]) -> bool {
    bytes.len() >= 4 && bytes.starts_with(&[0xff, 0xd8]) && bytes.ends_with(&[0xff, 0xd9])
}

/// A JPEG picture as RGBA pixels; None when it does not decode.
fn decode(jpeg: &[u8], at: Millis) -> Option<CameraFrame> {
    let options = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGBA);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(jpeg), options);
    let rgba = decoder.decode().ok()?;
    let info = decoder.info()?;
    let frame =
        CameraFrame { width: u32::from(info.width), height: u32::from(info.height), rgba: rgba.into(), at };
    frame.is_consistent().then_some(frame)
}

fn now_ms() -> Millis {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_millis() as Millis)
}

/// Where a `ws://` stream is.
#[derive(Clone, Debug)]
struct Address {
    host: String,
    port: u16,
    path: String,
}

impl Address {
    fn of(url: &str) -> Result<Self, CameraError> {
        let unknown =
            || CameraError::NotAvailable(format!("The camera's address is not one OpenSpindle reads: {url}"));
        let rest = url.strip_prefix("ws://").ok_or_else(unknown)?;
        let (authority, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
        let (host, port) = match authority.rsplit_once(':') {
            Some((host, port)) => (host, port.parse().map_err(|_| unknown())?),
            None => (authority, 80),
        };
        if host.is_empty() {
            return Err(unknown());
        }
        let path = if path.is_empty() { "/".to_owned() } else { path.to_owned() };
        Ok(Self { host: host.to_owned(), port, path })
    }
}

/// A WebSocket client connection, as much of RFC 6455 as the camera needs: binary messages in,
/// its masked requests and pongs out.
struct Socket {
    stream: TcpStream,
    /// What has been read and not yet taken.
    read: Vec<u8>,
}

impl Socket {
    /// Connects, upgrades and asks for the pictures.
    async fn open(address: &Address) -> Result<Self, String> {
        let stream = TcpStream::connect((address.host.as_str(), address.port))
            .await
            .map_err(|error| format!("could not connect to {}:{}: {error}", address.host, address.port))?;
        let mut socket = Self { stream, read: Vec::new() };
        let key = base64::engine::general_purpose::STANDARD.encode(&nonce()[..16]);
        let request = format!(
            "GET {} HTTP/1.1\r\nHost: {}:{}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
             Sec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n",
            address.path, address.host, address.port
        );
        socket.stream.write_all(request.as_bytes()).await.map_err(|error| error.to_string())?;
        let end = loop {
            if let Some(at) = socket.read.windows(4).position(|window| window == b"\r\n\r\n") {
                break at + 4;
            }
            if socket.read.len() > MAX_HEADER_BYTES {
                return Err("the camera's answer to the upgrade is too long".to_owned());
            }
            socket.fill().await?;
        };
        let head = String::from_utf8_lossy(&socket.read[..end]).into_owned();
        let status = head.lines().next().unwrap_or_default();
        if status.split_whitespace().nth(1) != Some("101") {
            return Err(format!("the camera refused the stream: {status}"));
        }
        socket.read.drain(..end);
        socket.send(0x1, b"start_stream").await?;
        Ok(socket)
    }

    /// Reads more from the connection; an error once it is closed.
    async fn fill(&mut self) -> Result<(), String> {
        let mut chunk = [0u8; 16 * 1024];
        let read = self.stream.read(&mut chunk).await.map_err(|error| error.to_string())?;
        if read == 0 {
            return Err("the camera closed the stream".to_owned());
        }
        self.read.extend_from_slice(&chunk[..read]);
        Ok(())
    }

    /// The next `n` bytes read.
    async fn take(&mut self, n: usize) -> Result<Vec<u8>, String> {
        while self.read.len() < n {
            self.fill().await?;
        }
        Ok(self.read.drain(..n).collect())
    }

    /// The next binary message, answering pings and skipping text on the way.
    async fn binary(&mut self) -> Result<Vec<u8>, String> {
        let mut message: Option<(u8, Vec<u8>)> = None;
        loop {
            let head = self.take(2).await?;
            let (fin, opcode, masked) = (head[0] & 0x80 != 0, head[0] & 0x0f, head[1] & 0x80 != 0);
            let length = match head[1] & 0x7f {
                126 => u64::from(u16::from_be_bytes(self.take(2).await?.try_into().unwrap_or_default())),
                127 => u64::from_be_bytes(self.take(8).await?.try_into().unwrap_or_default()),
                short => u64::from(short),
            };
            let held = message.as_ref().map_or(0, |(_, data)| data.len());
            if length > (MAX_FRAME_BYTES - held.min(MAX_FRAME_BYTES)) as u64 {
                return Err("a picture is larger than 4 MiB".to_owned());
            }
            let mask = match masked {
                true => Some(self.take(4).await?),
                false => None,
            };
            let mut payload = self.take(length as usize).await?;
            if let Some(mask) = mask {
                for (i, byte) in payload.iter_mut().enumerate() {
                    *byte ^= mask[i % 4];
                }
            }
            match opcode {
                0x8 => return Err("the camera closed the stream".to_owned()),
                0x9 => self.send(0xa, &payload).await?,
                0xa => {}
                0x0 => match &mut message {
                    Some((_, data)) => data.extend_from_slice(&payload),
                    None => return Err("the camera sent a continuation without a message".to_owned()),
                },
                0x1 | 0x2 => message = Some((opcode, payload)),
                other => return Err(format!("the camera sent an unknown frame ({other})")),
            }
            // A whole message: a picture when binary; text, such as an acknowledgement, is not.
            if fin
                && opcode < 0x8
                && let Some((0x2, data)) = message.take()
            {
                return Ok(data);
            }
        }
    }

    /// Sends one frame of `opcode`, masked as a client's must be.
    async fn send(&mut self, opcode: u8, payload: &[u8]) -> Result<(), String> {
        let mut frame = vec![0x80 | opcode];
        match payload.len() {
            n if n < 126 => frame.push(0x80 | n as u8),
            n if n <= usize::from(u16::MAX) => {
                frame.push(0x80 | 126);
                frame.extend_from_slice(&(n as u16).to_be_bytes());
            }
            n => {
                frame.push(0x80 | 127);
                frame.extend_from_slice(&(n as u64).to_be_bytes());
            }
        }
        let mask = nonce();
        frame.extend_from_slice(&mask[..4]);
        frame.extend(payload.iter().enumerate().map(|(i, byte)| byte ^ mask[i % 4]));
        self.stream.write_all(&frame).await.map_err(|error| error.to_string())
    }
}

/// Bytes that differ each call, for the upgrade's key and the frames' masks (which only need to
/// be unpredictable to proxies, not secret).
fn nonce() -> [u8; 32] {
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_nanos());
    let count = COUNT.fetch_add(1, Ordering::Relaxed);
    let mut hasher = Sha256::new();
    hasher.update(nanos.to_le_bytes());
    hasher.update(count.to_le_bytes());
    hasher.update(std::process::id().to_le_bytes());
    hasher.finalize().into()
}
