use serde_json::Value;

/// One message as it crosses the transport, in this layout:
///
/// ```text
/// u32 LE  length of the JSON
/// [u8]    the message as UTF-8 JSON, each byte array in it replaced by {"$bytes": index}
/// then, per byte array, in index order:
/// u32 LE  its length
/// [u8]    its bytes
/// ```
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Frame {
    pub message: Value,
    pub blobs: Vec<Vec<u8>>,
}

#[derive(Debug, thiserror::Error)]
pub enum FrameError {
    #[error("The frame ends early.")]
    Truncated,
    #[error("The frame's message is not JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("The frame has {0} bytes after its last part.")]
    Trailing(usize),
}

fn take<'a>(bytes: &mut &'a [u8], length: usize) -> Result<&'a [u8], FrameError> {
    if bytes.len() < length {
        return Err(FrameError::Truncated);
    }
    let (head, rest) = bytes.split_at(length);
    *bytes = rest;
    Ok(head)
}

fn take_length(bytes: &mut &[u8]) -> Result<usize, FrameError> {
    let head = take(bytes, 4)?;
    let length = u32::from_le_bytes([head[0], head[1], head[2], head[3]]);
    Ok(length as usize)
}

impl Frame {
    pub fn new(message: Value) -> Self {
        Self { message, blobs: Vec::new() }
    }

    pub fn decode(mut bytes: &[u8]) -> Result<Self, FrameError> {
        let length = take_length(&mut bytes)?;
        let message = serde_json::from_slice(take(&mut bytes, length)?)?;
        let mut blobs = Vec::new();
        while !bytes.is_empty() {
            if bytes.len() < 4 {
                return Err(FrameError::Trailing(bytes.len()));
            }
            let length = take_length(&mut bytes)?;
            blobs.push(take(&mut bytes, length)?.to_vec());
        }
        Ok(Self { message, blobs })
    }

    pub fn encode(&self) -> Vec<u8> {
        let json = serde_json::to_vec(&self.message).unwrap_or_else(|_| b"null".to_vec());
        let blob_bytes: usize = self.blobs.iter().map(|blob| blob.len() + 4).sum();
        let mut out = Vec::with_capacity(4 + json.len() + blob_bytes);
        out.extend_from_slice(&(json.len() as u32).to_le_bytes());
        out.extend_from_slice(&json);
        for blob in &self.blobs {
            out.extend_from_slice(&(blob.len() as u32).to_le_bytes());
            out.extend_from_slice(blob);
        }
        out
    }
}
