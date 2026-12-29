//! The serving side of OpenSpindle's RPC protocol: calls answered with a result or an error,
//! cancellable by the caller, and subscriptions that stream events until the caller cancels them
//! or the server ends them.
//!
//! Messages cross as frames (`frame`): JSON with the bytes it carries beside it, never as base64
//! text. Params are checked as each handler deserializes them.

mod error;
mod frame;
mod payload;
mod server;

pub use error::{ErrorCode, RpcError};
pub use frame::{Frame, FrameError};
pub use payload::{BlobRef, Params, Reply};
pub use server::{Budget, CallContext, Connection, Emitter, Service, Unsubscribe};
