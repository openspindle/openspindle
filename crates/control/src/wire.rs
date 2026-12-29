//! Frames on a byte stream: each `openspindle_rpc::Frame` behind its length, so a stream carries
//! one after another.
//!
//! ```text
//! u32 LE  the encoded frame's length
//! [u8]    the encoded frame (openspindle_rpc::Frame::encode)
//! ```

use openspindle_rpc::{ErrorCode as RpcCode, Frame, RpcError};
use serde_json::{Value, json};

use crate::calls::{CallError, ErrorCode};

/// The longest frame either side takes, bytes.
pub const MAX_FRAME: usize = 16 * 1024 * 1024;

/// A frame as it goes on the stream.
pub fn encode(frame: &Frame) -> Vec<u8> {
    let body = frame.encode();
    let mut out = Vec::with_capacity(4 + body.len());
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend_from_slice(&body);
    out
}

/// A frame's length from its 4-byte prefix, if it is one either side takes.
pub fn length(prefix: [u8; 4]) -> Option<usize> {
    let length = u32::from_le_bytes(prefix) as usize;
    (length <= MAX_FRAME).then_some(length)
}

/// A call's error as it crosses: the rpc code nearest it, with the call's own code in `data`.
pub fn to_rpc(error: CallError) -> RpcError {
    let code = match error.code {
        ErrorCode::UnknownMethod => RpcCode::NotFound,
        ErrorCode::BadParams => RpcCode::InvalidParams,
        ErrorCode::Internal | ErrorCode::NotRun | ErrorCode::MayHaveRun => RpcCode::Internal,
    };
    RpcError::new(code, error.message).with_data(json!({ "code": error.code }))
}

/// A call's error from what crossed.
pub fn from_rpc(error: &Value) -> CallError {
    let message = error.get("message").and_then(Value::as_str).unwrap_or("The call failed.").to_owned();
    let code = error
        .pointer("/data/code")
        .cloned()
        .and_then(|code| serde_json::from_value::<ErrorCode>(code).ok())
        .unwrap_or(ErrorCode::Internal);
    CallError { code, message }
}
