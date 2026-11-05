//! Makera controller framing, shared by the app and the simulator:
//! 0x8668 | length u16 | type u8 | payload | CRC-16/XMODEM u16 | 0x55AA,
//! where length counts type + payload + CRC.

/// The frame types.
pub mod frame_types {
    pub const CONTROL: u8 = 0xa1;
    pub const COMMAND: u8 = 0xa2;
    pub const FILE_START: u8 = 0xb0;
    pub const FILE_MD5: u8 = 0xb1;
    pub const FILE_VIEW: u8 = 0xb2;
    pub const FILE_DATA: u8 = 0xb3;
    pub const FILE_END: u8 = 0xb4;
    pub const FILE_CANCEL: u8 = 0xb5;
    pub const FILE_RETRY: u8 = 0xb6;
    pub const STATUS: u8 = 0x81;
    pub const DIAGNOSTICS: u8 = 0x82;
    pub const LOAD_INFO: u8 = 0x83;
    pub const LOAD_FINISH: u8 = 0x84;
    pub const LOAD_ERROR: u8 = 0x85;
    pub const NORMAL_INFO: u8 = 0x90;
}

/// File data frames carry an 8 KiB block plus a 4-byte sequence.
pub const FILE_BLOCK_BYTES: usize = 8192;
const MAX_PAYLOAD: usize = 512;
const MAX_DATA_PAYLOAD: usize = FILE_BLOCK_BYTES + 4;
const MAX_BUFFER: usize = 131_072;
const MAX_SKIPPED: usize = 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub kind: u8,
    pub payload: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct FrameError(pub String);

/// CRC-16/XMODEM, matching the firmware's crc16_ccitt.
pub fn crc16(data: &[u8]) -> u16 {
    let mut crc: u16 = 0;
    for byte in data {
        crc ^= u16::from(*byte) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 { (crc << 1) ^ 0x1021 } else { crc << 1 };
        }
    }
    crc
}

fn payload_limit(kind: u8) -> usize {
    if kind == frame_types::FILE_DATA { MAX_DATA_PAYLOAD } else { MAX_PAYLOAD }
}

pub fn encode_frame(kind: u8, payload: &[u8]) -> Result<Vec<u8>, FrameError> {
    let limit = payload_limit(kind);
    if payload.len() > limit {
        return Err(FrameError(format!("Frame payload exceeds {limit} bytes.")));
    }
    // The limit keeps the length within a u16.
    let length =
        u16::try_from(payload.len() + 3).map_err(|_| FrameError("Frame payload is too large.".into()))?;
    let mut frame = Vec::with_capacity(payload.len() + 9);
    frame.extend_from_slice(&0x8668u16.to_be_bytes());
    frame.extend_from_slice(&length.to_be_bytes());
    frame.push(kind);
    frame.extend_from_slice(payload);
    let crc = crc16(&frame[2..]);
    frame.extend_from_slice(&crc.to_be_bytes());
    frame.extend_from_slice(&0x55aau16.to_be_bytes());
    Ok(frame)
}

fn header_index(buffer: &[u8]) -> Option<usize> {
    buffer.windows(2).position(|pair| pair == [0x86, 0x68])
}

fn u16_at(buffer: &[u8], index: usize) -> u16 {
    u16::from_be_bytes([buffer[index], buffer[index + 1]])
}

/// Bounded stream decoder; a corrupt frame is an error, never a guess.
#[derive(Debug, Default)]
pub struct FrameDecoder {
    buffer: Vec<u8>,
    skipped: usize,
}

impl FrameDecoder {
    pub fn push(&mut self, chunk: &[u8]) -> Result<Vec<Frame>, FrameError> {
        if self.buffer.len() + chunk.len() > MAX_BUFFER {
            return Err(FrameError("Machine frame buffer exceeded its limit.".into()));
        }
        self.buffer.extend_from_slice(chunk);
        let mut frames = vec![];
        while self.buffer.len() >= 2 {
            match header_index(&self.buffer) {
                None => {
                    let keep = usize::from(self.buffer.last() == Some(&0x86));
                    let drop = self.buffer.len() - keep;
                    self.skipped += drop;
                    self.buffer.drain(..drop);
                }
                Some(header) if header > 0 => {
                    self.skipped += header;
                    self.buffer.drain(..header);
                }
                Some(_) => {}
            }
            if self.skipped > MAX_SKIPPED {
                return Err(FrameError("Machine did not return Makera framed data.".into()));
            }
            if self.buffer.len() < 5 {
                break;
            }
            let length = usize::from(u16_at(&self.buffer, 2));
            let kind = self.buffer[4];
            if length < 3 || length - 3 > payload_limit(kind) {
                return Err(FrameError("Invalid machine frame length.".into()));
            }
            let total = length + 6;
            if self.buffer.len() < total {
                break;
            }
            if u16_at(&self.buffer, total - 2) != 0x55aa {
                return Err(FrameError("Invalid machine frame footer.".into()));
            }
            if u16_at(&self.buffer, total - 4) != crc16(&self.buffer[2..length + 2]) {
                return Err(FrameError("Machine frame CRC verification failed.".into()));
            }
            frames.push(Frame { kind, payload: self.buffer[5..total - 4].to_vec() });
            self.buffer.drain(..total);
            self.skipped = 0;
        }
        Ok(frames)
    }
}
