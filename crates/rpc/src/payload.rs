use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::RpcError;

/// Where a byte array sits in a message: the page's byte array, carried beside the JSON.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlobRef {
    #[serde(rename = "$bytes")]
    pub index: usize,
}

/// A call's params: its JSON, and the byte arrays it carries, each taken once.
#[derive(Debug, Default)]
pub struct Params {
    value: Value,
    blobs: Vec<Option<Vec<u8>>>,
}

impl Params {
    pub fn new(value: Value, blobs: Vec<Vec<u8>>) -> Self {
        Self { value, blobs: blobs.into_iter().map(Some).collect() }
    }

    pub fn json(value: Value) -> Self {
        Self::new(value, Vec::new())
    }

    /// The params as `T`, which says what they must be; they fail as INVALID_PARAMS otherwise.
    /// Absent params (the page's `undefined`) read as JSON null.
    pub fn parse<T: DeserializeOwned>(&self, name: &str) -> Result<T, RpcError> {
        T::deserialize(&self.value).map_err(|error| RpcError::invalid_params(format!("{name}: {error}")))
    }

    /// The bytes a `BlobRef` in the params points to.
    pub fn bytes(&mut self, blob: BlobRef) -> Result<Vec<u8>, RpcError> {
        self.blobs
            .get_mut(blob.index)
            .and_then(Option::take)
            .ok_or_else(|| RpcError::invalid_params("Expected bytes."))
    }
}

/// What a call answers: JSON, or nothing (which JSON null is not), with the byte arrays the JSON points to.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Reply {
    pub(crate) value: Option<Value>,
    pub(crate) blobs: Vec<Vec<u8>>,
}

impl Reply {
    pub fn void() -> Self {
        Self::default()
    }

    pub fn json(value: impl Serialize) -> Result<Self, RpcError> {
        let value = serde_json::to_value(value)
            .map_err(|error| RpcError::internal(format!("The reply could not be written: {error}")))?;
        Ok(Self { value: Some(value), blobs: Vec::new() })
    }

    pub fn bytes(bytes: Vec<u8>) -> Self {
        Self { value: Some(serde_json::json!({ "$bytes": 0 })), blobs: vec![bytes] }
    }

    /// Bytes, or null where there are none.
    pub fn optional_bytes(bytes: Option<Vec<u8>>) -> Self {
        match bytes {
            Some(bytes) => Self::bytes(bytes),
            None => Self { value: Some(Value::Null), blobs: Vec::new() },
        }
    }

    pub fn value(&self) -> Option<&Value> {
        self.value.as_ref()
    }

    pub fn blobs(&self) -> &[Vec<u8>] {
        &self.blobs
    }
}
