//! How the composition names its members: a node by its id among its siblings (`NodeId`), a node
//! of a model by the ids from the model's root down to it (`NodePath`), and a node of a setup by
//! its occurrence and that path (`NodeRef`).

use std::fmt;

use openspindle_machine_contract::Invalid;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::primitives::{check, validate_entity_id};

/// A node's id: unique among its siblings (an occurrence's among all occurrences of its setup), and never
/// changes, so references name it by this.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct NodeId(pub String);

impl NodeId {
    pub fn new(id: &str) -> Self {
        Self(id.to_owned())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// An entity id without a `/`, which paths are written with.
    pub fn validate(&self) -> Result<(), Invalid> {
        validate_entity_id(&self.0)?;
        check(!self.0.contains('/'), "An id has no \"/\" in it.")
    }
}

impl fmt::Display for NodeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A node of a model: the ids of the children from its root down to it; none for the root.
/// Files write it as the ids joined by `/` ("base/sliding-jaw"), the root as "".
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NodePath(pub Vec<NodeId>);

impl NodePath {
    /// The model's root.
    pub fn root() -> Self {
        Self(Vec::new())
    }

    /// The node down these ids from the root.
    pub fn of(ids: &[&str]) -> Self {
        Self(ids.iter().map(|id| NodeId::new(id)).collect())
    }

    pub fn is_root(&self) -> bool {
        self.0.is_empty()
    }

    pub fn ids(&self) -> &[NodeId] {
        &self.0
    }

    /// Its child `id`.
    pub fn child(&self, id: &NodeId) -> Self {
        let mut ids = self.0.clone();
        ids.push(id.clone());
        Self(ids)
    }

    /// The node it is a child of; None for the root.
    pub fn parent(&self) -> Option<Self> {
        let (_, parent) = self.0.split_last()?;
        Some(Self(parent.to_vec()))
    }

    /// The node down its first `depth` ids.
    pub fn prefix(&self, depth: usize) -> Self {
        Self(self.0[..depth.min(self.0.len())].to_vec())
    }

    /// Whether it is `other` or below it.
    pub fn starts_with(&self, other: &NodePath) -> bool {
        self.0.starts_with(&other.0)
    }

    pub fn validate(&self) -> Result<(), Invalid> {
        self.0.iter().try_for_each(NodeId::validate)
    }
}

impl fmt::Display for NodePath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let ids: Vec<&str> = self.0.iter().map(NodeId::as_str).collect();
        f.write_str(&ids.join("/"))
    }
}

impl Serialize for NodePath {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for NodePath {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        if text.is_empty() {
            return Ok(Self::root());
        }
        Ok(Self(text.split('/').map(NodeId::new).collect()))
    }
}

/// A node of a setup: an occurrence, and the node of its model down `node` from the model's root.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NodeRef {
    pub occurrence: NodeId,
    #[serde(default, skip_serializing_if = "NodePath::is_root")]
    pub node: NodePath,
}

impl NodeRef {
    /// The root of the occurrence's model: the occurrence itself.
    pub fn root(use_id: &NodeId) -> Self {
        Self { occurrence: use_id.clone(), node: NodePath::root() }
    }

    pub fn new(use_id: &NodeId, node: NodePath) -> Self {
        Self { occurrence: use_id.clone(), node }
    }

    pub fn validate(&self) -> Result<(), Invalid> {
        self.occurrence.validate()?;
        self.node.validate()
    }
}

impl fmt::Display for NodeRef {
    /// "vise", or "vise/sliding-jaw".
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.node.is_root() {
            true => write!(f, "{}", self.occurrence),
            false => write!(f, "{}/{}", self.occurrence, self.node),
        }
    }
}
