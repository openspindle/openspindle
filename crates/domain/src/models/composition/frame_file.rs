//! Frames as the composition's files have them, exactly as the domain holds them: an origin
//! (`offset`, mm) and the frame's axes (`axes`: its x, y and z, none unturned).

use std::collections::BTreeMap;

use openspindle_machine_contract::Invalid;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::path::NodePath;
use crate::geometry::rotation::Frame3;
use crate::primitives::{Point3, validate_point3};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FrameFile {
    offset: Point3,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    axes: Option<[Point3; 3]>,
}

impl From<&Frame3> for FrameFile {
    fn from(frame: &Frame3) -> Self {
        Self { offset: frame.origin, axes: (!frame.is_unturned()).then(|| frame.columns()) }
    }
}

impl From<FrameFile> for Frame3 {
    fn from(file: FrameFile) -> Self {
        match file.axes {
            Some([x, y, z]) => Frame3 { origin: file.offset, x, y, z },
            None => Frame3::at(file.offset),
        }
    }
}

pub(crate) fn serialize<S: Serializer>(frame: &Frame3, serializer: S) -> Result<S::Ok, S::Error> {
    FrameFile::from(frame).serialize(serializer)
}

pub(crate) fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Frame3, D::Error> {
    FrameFile::deserialize(deserializer).map(Frame3::from)
}

pub(crate) fn is_identity(frame: &Frame3) -> bool {
    *frame == Frame3::IDENTITY
}

/// Frames by node path, as a map from the path's text.
pub(crate) mod by_path {
    use super::*;

    pub(crate) fn serialize<S: Serializer>(
        frames: &BTreeMap<NodePath, Frame3>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.collect_map(frames.iter().map(|(path, frame)| (path, FrameFile::from(frame))))
    }

    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<BTreeMap<NodePath, Frame3>, D::Error> {
        let files = BTreeMap::<NodePath, FrameFile>::deserialize(deserializer)?;
        Ok(files.into_iter().map(|(path, file)| (path, Frame3::from(file))).collect())
    }
}

/// A frame of coordinates within bounds that only turns and moves.
pub(crate) fn validate_frame(frame: &Frame3) -> Result<(), Invalid> {
    for point in [frame.origin, frame.x, frame.y, frame.z] {
        validate_point3(&point)?;
    }
    match frame.is_rigid() {
        true => Ok(()),
        false => Err(Invalid::new("A frame may only turn and move.")),
    }
}
