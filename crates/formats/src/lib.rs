//! File formats: the project file (STEP-NC), tool libraries, GLB models and the import of
//! programs and Autodesk Fusion setups. `platform` holds the platform
//! contract's file kinds, which the formats name.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#![allow(clippy::module_inception)]

pub mod base64_json;
pub mod import;
pub mod json;
pub mod models;
pub mod platform;
pub mod project;
pub mod schema;
pub mod setup_envelope;
pub mod tool_library;
