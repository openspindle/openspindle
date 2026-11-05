//! A user-facing machine failure; the message is shown as-is.

pub use openspindle_machine_contract::errors::MachineErrorCode;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct MachineError {
    pub code: MachineErrorCode,
    pub message: String,
}

impl MachineError {
    pub fn new(code: MachineErrorCode, message: impl Into<String>) -> Self {
        Self { code, message: message.into() }
    }

    pub fn is(&self, code: MachineErrorCode) -> bool {
        self.code == code
    }
}

pub fn cancelled() -> MachineError {
    MachineError::new(MachineErrorCode::Cancelled, "The request was cancelled.")
}

pub fn connection_lost(message: impl Into<String>) -> MachineError {
    MachineError::new(MachineErrorCode::ConnectionLost, message)
}

pub fn timeout(message: impl Into<String>) -> MachineError {
    MachineError::new(MachineErrorCode::Timeout, message)
}

pub fn refused(message: impl Into<String>) -> MachineError {
    MachineError::new(MachineErrorCode::Refused, message)
}

pub fn rejected(message: impl Into<String>) -> MachineError {
    MachineError::new(MachineErrorCode::Rejected, message)
}

pub type MachineResult<T> = Result<T, MachineError>;
