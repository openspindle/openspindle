//! Upload and full readback of one program file over Makera's file frames.

use std::sync::Arc;

use super::codec::{FILE_BLOCK_BYTES, frame_types};
use crate::firmware::adapter::{InboundFrame, OutboundFrame, TransferError, TransferProtocol, TransferStage};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    UploadMd5,
    UploadData,
    ReadbackMd5,
    ReadbackView,
    ReadbackData,
    Done,
}

const COMPLETION: &[u8] = b"ok\r\n";

/// The device's end of a file: empty, or `ok`.
pub(super) fn is_completion(frame: &InboundFrame) -> bool {
    frame.kind == frame_types::FILE_END && (frame.payload.is_empty() || frame.payload == COMPLETION)
}

/// The big-endian u32 at `offset`; 0 past the end, so callers check the length first.
pub(super) fn read_u32(bytes: &[u8], offset: usize) -> u32 {
    bytes
        .get(offset..offset.saturating_add(4))
        .and_then(|word| word.try_into().ok())
        .map_or(0, u32::from_be_bytes)
}

/// The big-endian u16 at `offset`; 0 past the end, so callers check the length first.
pub(super) fn read_u16(bytes: &[u8], offset: usize) -> u16 {
    bytes
        .get(offset..offset.saturating_add(2))
        .and_then(|word| word.try_into().ok())
        .map_or(0, u16::from_be_bytes)
}

/// A count as the wire's u32; no file the transfer takes comes near its limit.
fn wire_u32(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

/// A stock Z1 may advertise a placeholder checksum; full readback stays mandatory.
pub fn advertised_md5(payload: &[u8]) -> Result<Option<String>, TransferError> {
    // Any byte above 126 (including all of UTF-8's multi-byte characters) is refused, so the
    // bytes are the text's characters one for one.
    if payload.len() > 128
        || payload.iter().any(|&code| code > 126 || (code < 32 && ![9, 10, 13].contains(&code)))
    {
        return Err(TransferError("Invalid uploaded-file checksum response.".into()));
    }
    let digest = String::from_utf8_lossy(payload).trim().to_ascii_lowercase();
    let valid = digest.len() == 32
        && digest.bytes().all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        && digest.bytes().any(|byte| byte != b'0');
    Ok(valid.then_some(digest))
}

/// How often the readback asks again for what the device has not answered.
const READBACK_REQUESTS: u32 = 2;

/// Upload (B0 upload, B1 MD5, device-driven B2/B3 requests, B4 end) then a full
/// readback (B0 download, B1, B2 view, B3 blocks, B4). Data is never retried; a readback request
/// the device leaves unanswered is asked again (`stalled`).
pub struct MakeraTransfer {
    step: Stage,
    uploaded_bytes: usize,
    verified_bytes: usize,
    blocks: usize,
    challenged: bool,
    last_upload: usize,
    readback_blocks: u32,
    readback_sequence: u32,
    end_acknowledgement_pending: bool,
    cancelled: bool,
    /// The readback's view or block request the device has yet to answer, and how often it was asked again.
    pending: Option<OutboundFrame>,
    asked_again: u32,
    /// Whether any request was asked again, so that the device may answer one twice.
    reasked: bool,
    bytes: Arc<[u8]>,
    md5: String,
    /// The digest as data, like the blocks: it is not a command.
    md5_frame: OutboundFrame,
    path: String,
}

impl MakeraTransfer {
    pub fn new(bytes: Arc<[u8]>, md5: &str, path: &str) -> Self {
        Self {
            step: Stage::UploadMd5,
            uploaded_bytes: 0,
            verified_bytes: 0,
            blocks: bytes.len().div_ceil(FILE_BLOCK_BYTES),
            challenged: false,
            last_upload: 0,
            readback_blocks: 0,
            readback_sequence: 0,
            end_acknowledgement_pending: false,
            cancelled: false,
            pending: None,
            asked_again: 0,
            reasked: false,
            md5: md5.to_owned(),
            md5_frame: OutboundFrame::bytes(frame_types::FILE_MD5, md5.as_bytes().to_vec()),
            path: path.to_owned(),
            bytes,
        }
    }

    fn ask(&mut self, frame: OutboundFrame) -> Vec<OutboundFrame> {
        self.pending = Some(frame.clone());
        self.asked_again = 0;
        vec![frame]
    }

    /// A second answer to a request asked again: the view, or a block verified already.
    fn answered_before(&self, frame: &InboundFrame) -> bool {
        let data = &frame.payload;
        self.reasked
            && (frame.kind == frame_types::FILE_VIEW
                || (frame.kind == frame_types::FILE_DATA
                    && data.len() > 4
                    && read_u32(data, 0) <= self.verified_blocks()))
    }

    /// How many readback blocks are verified.
    fn verified_blocks(&self) -> u32 {
        if self.step == Stage::Done { self.readback_blocks } else { self.readback_sequence.saturating_sub(1) }
    }

    fn request_readback_block(&mut self) -> OutboundFrame {
        self.readback_sequence = self.readback_sequence.saturating_add(1);
        OutboundFrame::bytes(frame_types::FILE_DATA, self.readback_sequence.to_be_bytes().to_vec())
    }

    /// The frames for an expected frame in the current stage; None for an unexpected one.
    fn advance(&mut self, frame: &InboundFrame) -> Result<Option<Vec<OutboundFrame>>, TransferError> {
        let data = frame.payload.as_slice();
        match self.step {
            Stage::UploadMd5 => {
                if frame.kind == frame_types::FILE_MD5 && data.is_empty() && !self.challenged {
                    self.challenged = true;
                    return Ok(Some(vec![self.md5_frame.clone()]));
                }
                if frame.kind == frame_types::FILE_VIEW && data.len() <= 6 {
                    self.step = Stage::UploadData;
                    let mut view = Vec::with_capacity(6);
                    view.extend_from_slice(&wire_u32(self.blocks).to_be_bytes());
                    view.extend_from_slice(
                        &u16::try_from(FILE_BLOCK_BYTES).unwrap_or(u16::MAX).to_be_bytes(),
                    );
                    return Ok(Some(vec![OutboundFrame::bytes(frame_types::FILE_VIEW, view)]));
                }
            }
            Stage::UploadData => {
                if frame.kind == frame_types::FILE_DATA && data.len() == 4 {
                    let sequence = read_u32(data, 0) as usize;
                    if sequence != self.last_upload + 1 || sequence > self.blocks {
                        return Err(TransferError("Unexpected upload block sequence.".into()));
                    }
                    self.uploaded_bytes = (self.last_upload * FILE_BLOCK_BYTES).min(self.bytes.len());
                    self.last_upload = sequence;
                    let start = (sequence - 1) * FILE_BLOCK_BYTES;
                    let end = (sequence * FILE_BLOCK_BYTES).min(self.bytes.len());
                    let chunk = self.bytes.get(start..end).unwrap_or_default();
                    let mut payload = Vec::with_capacity(4 + chunk.len());
                    payload.extend_from_slice(data);
                    payload.extend_from_slice(chunk);
                    return Ok(Some(vec![OutboundFrame::bytes(frame_types::FILE_DATA, payload)]));
                }
                if is_completion(frame) && self.last_upload == self.blocks {
                    self.step = Stage::ReadbackMd5;
                    self.uploaded_bytes = self.bytes.len();
                    return Ok(Some(vec![OutboundFrame::text(
                        frame_types::FILE_START,
                        format!("download {}\n", self.path),
                    )]));
                }
            }
            Stage::ReadbackMd5 => {
                if frame.kind == frame_types::FILE_MD5 {
                    let advertised = advertised_md5(data)?;
                    if advertised.is_some_and(|digest| digest != self.md5) {
                        return Err(TransferError("Uploaded file checksum does not match.".into()));
                    }
                    self.step = Stage::ReadbackView;
                    return Ok(Some(self.ask(OutboundFrame::bytes(frame_types::FILE_VIEW, vec![]))));
                }
            }
            Stage::ReadbackView => {
                if frame.kind == frame_types::FILE_VIEW && (data.len() == 4 || data.len() == 6) {
                    self.readback_blocks = read_u32(data, 0);
                    let block_size = usize::from(read_u16(data, 4));
                    if self.readback_blocks < 1
                        || self.readback_blocks as usize > self.bytes.len()
                        || (data.len() == 6 && !(1..=FILE_BLOCK_BYTES).contains(&block_size))
                    {
                        return Err(TransferError("Invalid file verification size.".into()));
                    }
                    self.step = Stage::ReadbackData;
                    let request = self.request_readback_block();
                    return Ok(Some(self.ask(request)));
                }
            }
            Stage::ReadbackData => {
                // A request asked again may be answered twice: its later answer is one verified already.
                if self.answered_before(frame) {
                    return Ok(Some(vec![]));
                }
                if frame.kind == frame_types::FILE_DATA
                    && data.len() > 4
                    && data.len() <= FILE_BLOCK_BYTES + 4
                {
                    let content = data.get(4..).unwrap_or_default();
                    let expected = self.bytes.get(self.verified_bytes..self.verified_bytes + content.len());
                    if read_u32(data, 0) != self.readback_sequence || expected != Some(content) {
                        return Err(TransferError(
                            "Uploaded file readback differs from the selected program.".into(),
                        ));
                    }
                    self.verified_bytes += content.len();
                    if self.readback_sequence < self.readback_blocks {
                        let request = self.request_readback_block();
                        return Ok(Some(self.ask(request)));
                    }
                    if self.verified_bytes != self.bytes.len() {
                        return Err(TransferError("Uploaded file readback is incomplete.".into()));
                    }
                    self.step = Stage::Done;
                    self.pending = None;
                    self.end_acknowledgement_pending = true;
                    return Ok(Some(vec![OutboundFrame::bytes(frame_types::FILE_END, vec![])]));
                }
            }
            Stage::Done => {
                if self.end_acknowledgement_pending && is_completion(frame) {
                    self.end_acknowledgement_pending = false;
                    return Ok(Some(vec![]));
                }
                if self.answered_before(frame) {
                    return Ok(Some(vec![]));
                }
            }
        }
        Ok(None)
    }
}

impl TransferProtocol for MakeraTransfer {
    fn total_bytes(&self) -> u64 {
        self.bytes.len() as u64
    }

    fn uploaded_bytes(&self) -> u64 {
        self.uploaded_bytes as u64
    }

    fn verified_bytes(&self) -> u64 {
        self.verified_bytes as u64
    }

    fn stage(&self) -> TransferStage {
        match self.step {
            Stage::Done => TransferStage::Done,
            Stage::UploadMd5 | Stage::UploadData => TransferStage::Upload,
            Stage::ReadbackMd5 | Stage::ReadbackView | Stage::ReadbackData => TransferStage::Readback,
        }
    }

    /// The device answers the readback's B4 with its own; until then it has the file open.
    fn finished(&self) -> bool {
        self.step == Stage::Done && !self.end_acknowledgement_pending
    }

    fn start(&mut self) -> Vec<OutboundFrame> {
        vec![
            OutboundFrame::text(frame_types::FILE_START, format!("upload {}\n", self.path)),
            self.md5_frame.clone(),
        ]
    }

    /// Idempotent: the cancel frame is sent at most once.
    fn cancel(&mut self) -> Vec<OutboundFrame> {
        if self.step == Stage::Done || self.cancelled {
            return vec![];
        }
        self.cancelled = true;
        vec![OutboundFrame::bytes(frame_types::FILE_CANCEL, vec![])]
    }

    /// The readback's unanswered request, asked again: the device cancels after about 9 s without
    /// one answered, as Makera's controller avoids by asking again. The upload's data is never sent
    /// twice, and its readback opens the file only once.
    fn stalled(&mut self) -> Vec<OutboundFrame> {
        let Some(pending) = self.pending.clone() else { return vec![] };
        if self.asked_again >= READBACK_REQUESTS {
            return vec![];
        }
        self.asked_again += 1;
        self.reasked = true;
        vec![pending]
    }

    fn receive(&mut self, frame: &InboundFrame) -> Result<Vec<OutboundFrame>, TransferError> {
        if frame.kind == frame_types::FILE_CANCEL {
            return Err(TransferError("The machine cancelled the file transfer.".into()));
        }
        if frame.kind == frame_types::FILE_RETRY {
            return Err(TransferError(
                "The machine requested a file retry. Run stopped without retrying.".into(),
            ));
        }
        self.advance(frame)?.ok_or_else(|| TransferError("Unexpected file transfer response.".into()))
    }
}
