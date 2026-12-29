//! A tool's checks: JSON within bounds, text and counts in range, a bundled or embedded
//! picture and model, the issues found and their messages, and the physical rules.

use openspindle_machine_contract::Invalid;
use openspindle_machine_contract::primitives::utf16_length;
use openspindle_nc::block::is_space;
use openspindle_nc::numbers::number_text;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

use super::*;

/// Whether a value is JSON of at most 50 levels of nesting.
pub fn is_json(value: &JsonValue) -> bool {
    json_within(value, 0)
}

pub(super) fn json_within(value: &JsonValue, depth: usize) -> bool {
    if depth > 50 {
        return false;
    }
    match value {
        JsonValue::Array(items) => items.iter().all(|item| json_within(item, depth + 1)),
        JsonValue::Object(entries) => entries.values().all(|item| json_within(item, depth + 1)),
        _ => true,
    }
}

/*
 * Issue messages are predicates ("must be …", "exceeds …"). tool_issue_message prefixes the
 * field path, giving the library's historic messages such as
 * "geometry.cornerRadius exceeds half the cutting diameter.".
 */
pub(super) const TEXT_LIMIT: usize = 4096;
pub(super) const REQUIRED_TEXT: &str = "must be a non-empty string.";
pub(super) const OPTIONAL_TEXT: &str = "must be text or unknown.";
pub(super) const UNSUPPORTED: &str = "is unsupported.";
pub(super) const PRESET_LIST: &str = "must be an array of at most 1000 entries.";
pub(super) const SEGMENT_LIST: &str = "must contain at most 1000 entries.";
pub(super) const LIST_LIMIT: usize = 1000;

/// A picture the app bundles ("/images/…").
pub fn is_bundled_image(image: &str) -> bool {
    image.strip_prefix("/images/").is_some_and(|name| !name.is_empty() && name.bytes().all(is_name_byte))
}

/// A 3D model the app bundles ("/models/….glb").
pub fn is_bundled_tool_model(model: &str) -> bool {
    model
        .strip_prefix("/models/")
        .and_then(|name| name.strip_suffix(".glb"))
        .is_some_and(|stem| !stem.is_empty() && stem.bytes().all(is_name_byte))
}

/// A byte of `[\w.-]`.
pub(super) fn is_name_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b'-')
}

/// Whether `text` is `prefix` and base64 (`[A-Za-z0-9+/]+={0,2}`).
pub(super) fn is_base64_url(text: &str, prefix: &str) -> bool {
    let Some(body) = text.strip_prefix(prefix) else { return false };
    let data = body.trim_end_matches('=');
    body.len() - data.len() <= 2
        && !data.is_empty()
        && data.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'+' || byte == b'/')
}

pub(super) const IMAGE: &str = "must be a bundled image or a PNG, JPEG or WebP data URL, or unknown.";
/// A chosen photo is kept in the tool as a data URL of at most this many characters.
pub const TOOL_IMAGE_LIMIT: usize = 400_000;

pub(super) fn is_image(image: &str) -> bool {
    is_bundled_image(image)
        || ["data:image/png;base64,", "data:image/jpeg;base64,", "data:image/webp;base64,"]
            .iter()
            .any(|prefix| is_base64_url(image, prefix))
}

pub(super) const MODEL: &str = "must be a bundled model or a binary glTF data URL, or unknown.";
/// A chosen 3D model (binary glTF) is kept in the tool; it may be this large.
pub const TOOL_MODEL_BYTES: usize = 1024 * 1024;
pub(super) const MODEL_PREFIX: &str = "data:model/gltf-binary;base64,";
/// Its data URL, of at most this many characters.
pub(super) const TOOL_MODEL_LIMIT: usize = MODEL_PREFIX.len() + 4 * TOOL_MODEL_BYTES.div_ceil(3);

pub(super) fn is_model(model: &str) -> bool {
    is_bundled_tool_model(model) || is_base64_url(model, MODEL_PREFIX)
}

/// A key of an issue's path: a field's name or an entry's index.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum IssueKey {
    Key(&'static str),
    Index(usize),
}

/// A tool schema issue: where it is, and what is wrong there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ToolIssue {
    pub message: String,
    pub path: Vec<IssueKey>,
}

/// "geometry.cornerRadius exceeds …", "presets[0].rpm must be …", "Tool must be …".
pub fn tool_issue_message(issue: &ToolIssue) -> String {
    let mut subject = String::new();
    for key in &issue.path {
        match key {
            IssueKey::Index(index) => subject.push_str(&format!("[{index}]")),
            IssueKey::Key(key) if !subject.is_empty() => {
                subject.push('.');
                subject.push_str(key);
            }
            IssueKey::Key(key) => subject.push_str(key),
        }
    }
    format!("{} {}", if subject.is_empty() { "Tool" } else { &subject }, issue.message)
}

/// Each issue's message once, in order.
pub fn issue_messages(issues: &[ToolIssue]) -> Vec<String> {
    let mut seen = HashSet::new();
    issues.iter().map(tool_issue_message).filter(|message| seen.insert(message.clone())).collect()
}

/// Lengths, mm.
pub(super) const LENGTH: (f64, f64) = (0.0, 100_000.0);
/// Angles, degrees.
pub(super) const ANGLE: (f64, f64) = (0.0, 180.0);
/// Spindle and surface speeds.
pub(super) const SPEED: (f64, f64) = (0.0, 1_000_000.0);
/// Feeds, and steps over and down.
pub(super) const FEED: (f64, f64) = (0.0, 10_000_000.0);
/// A post processor's register numbers.
pub(super) const REGISTER: (i64, i64) = (0, 999_999);

/// The issues a tool's fields have, each at its path ("geometry", "cornerRadius").
#[derive(Default)]
pub(super) struct Check {
    issues: Vec<ToolIssue>,
}

impl Check {
    fn issue(&mut self, path: &[IssueKey], message: &str) {
        self.issues.push(ToolIssue { message: message.to_owned(), path: path.to_vec() });
    }

    /// Text with a character that is not whitespace, of at most 4096 characters.
    fn required_text(&mut self, path: &[IssueKey], text: &str) {
        if utf16_length(text) > TEXT_LIMIT || text.chars().all(is_space) {
            self.issue(path, REQUIRED_TEXT);
        }
    }

    /// Text of at most 4096 characters, or none.
    fn optional_text(&mut self, path: &[IssueKey], text: Option<&String>) {
        if text.is_some_and(|text| utf16_length(text) > TEXT_LIMIT) {
            self.issue(path, OPTIONAL_TEXT);
        }
    }

    /// A number within `min..=max`, or none.
    fn measure(&mut self, path: &[IssueKey], value: Option<f64>, (min, max): (f64, f64)) {
        if value.is_some_and(|value| !(min..=max).contains(&value)) {
            let rule =
                format!("must be a number from {} to {}, or unknown.", number_text(min), number_text(max));
            self.issue(path, &rule);
        }
    }

    /// An integer within `min..=max`, or none.
    fn count(&mut self, path: &[IssueKey], value: Option<i64>, (min, max): (i64, i64)) {
        if value.is_some_and(|value| !(min..=max).contains(&value)) {
            self.issue(path, &format!("must be an integer from {min} to {max}, or unknown."));
        }
    }

    /// Text fields of `object`, at `at` then each key.
    fn texts(&mut self, at: &[IssueKey], fields: &[(&'static str, Option<&String>)]) {
        for (key, text) in fields {
            self.optional_text(&[at, &[IssueKey::Key(key)]].concat(), *text);
        }
    }

    fn measures(&mut self, at: &[IssueKey], fields: &[(&'static str, Option<f64>, (f64, f64))]) {
        for (key, value, range) in fields {
            self.measure(&[at, &[IssueKey::Key(key)]].concat(), *value, *range);
        }
    }

    /// At most 1000 segments, each of lengths.
    fn segments(&mut self, at: &[IssueKey], segments: &[ToolSegment]) {
        if segments.len() > LIST_LIMIT {
            self.issue(at, SEGMENT_LIST);
        }
        for (index, segment) in segments.iter().enumerate() {
            let at = [at, &[IssueKey::Index(index)]].concat();
            self.measures(
                &at,
                &[
                    ("height", segment.height, LENGTH),
                    ("upperDiameter", segment.upper_diameter, LENGTH),
                    ("lowerDiameter", segment.lower_diameter, LENGTH),
                ],
            );
        }
    }

    fn geometry(&mut self, geometry: &ToolGeometry) {
        let at = [IssueKey::Key("geometry")];
        let g = geometry;
        self.measures(
            &at,
            &[
                ("shankDiameter", g.shank_diameter, LENGTH),
                ("fluteLength", g.flute_length, LENGTH),
                ("overallLength", g.overall_length, LENGTH),
                ("bodyLength", g.body_length, LENGTH),
                ("shoulderLength", g.shoulder_length, LENGTH),
                ("shoulderDiameter", g.shoulder_diameter, LENGTH),
                ("tipDiameter", g.tip_diameter, LENGTH),
                ("tipLength", g.tip_length, LENGTH),
                ("pointAngle", g.point_angle, ANGLE),
                ("taperAngle", g.taper_angle, ANGLE),
                ("cornerRadius", g.corner_radius, LENGTH),
                ("assemblyGaugeLength", g.assembly_gauge_length, LENGTH),
            ],
        );
        self.count(&[at[0].clone(), IssueKey::Key("numberOfTeeth")], g.number_of_teeth, (0, 1000));
        self.measures(
            &at,
            &[
                ("threadPitchMin", g.thread_pitch_min, LENGTH),
                ("threadPitchMax", g.thread_pitch_max, LENGTH),
                ("threadProfileAngle", g.thread_profile_angle, ANGLE),
                ("maxDiameter", g.max_diameter, LENGTH),
                ("upperRadius", g.upper_radius, LENGTH),
            ],
        );
        self.texts(&at, &[("taperedTip", g.tapered_tip.as_ref()), ("threadTip", g.thread_tip.as_ref())]);
    }

    fn holder(&mut self, holder: &ToolHolder) {
        let at = [IssueKey::Key("holder")];
        self.texts(
            &at,
            &[
                ("name", holder.name.as_ref()),
                ("vendor", holder.vendor.as_ref()),
                ("productId", holder.product_id.as_ref()),
                ("productLink", holder.product_link.as_ref()),
            ],
        );
        self.measures(&at, &[("gaugeLength", holder.gauge_length, LENGTH)]);
        self.segments(&[at[0].clone(), IssueKey::Key("segments")], &holder.segments);
    }

    /// At most 1000 presets, each named and of speeds and feeds in range, their ids unique.
    fn presets(&mut self, presets: &[CuttingPreset]) {
        let at = [IssueKey::Key("presets")];
        if presets.len() > LIST_LIMIT {
            self.issue(&at, PRESET_LIST);
        }
        let mut ids = HashSet::new();
        for (index, preset) in presets.iter().enumerate() {
            let at = [at[0].clone(), IssueKey::Index(index)];
            let key = |key: &'static str| [at[0].clone(), at[1].clone(), IssueKey::Key(key)];
            self.required_text(&key("id"), &preset.id);
            self.required_text(&key("name"), &preset.name);
            self.texts(
                &at,
                &[
                    ("material", preset.material.as_ref()),
                    ("coolant", preset.coolant.as_ref()),
                    ("description", preset.description.as_ref()),
                ],
            );
            self.measures(
                &at,
                &[
                    ("rpm", preset.rpm, SPEED),
                    ("rampRpm", preset.ramp_rpm, SPEED),
                    ("feedRate", preset.feed_rate, FEED),
                    ("plungeFeed", preset.plunge_feed, FEED),
                    ("rampFeed", preset.ramp_feed, FEED),
                    ("leadInFeed", preset.lead_in_feed, FEED),
                    ("leadOutFeed", preset.lead_out_feed, FEED),
                    ("feedPerTooth", preset.feed_per_tooth, FEED),
                    ("feedPerRevolution", preset.feed_per_revolution, FEED),
                    ("stepover", preset.stepover, FEED),
                    ("stepdown", preset.stepdown, FEED),
                    ("cuttingSpeed", preset.cutting_speed, SPEED),
                    ("rampAngle", preset.ramp_angle, ANGLE),
                    ("transitionFeed", preset.transition_feed, FEED),
                    ("retractFeed", preset.retract_feed, FEED),
                ],
            );
            if !ids.insert(preset.id.as_str()) {
                self.issue(&key("id"), "must be unique.");
            }
        }
    }

    fn post_process(&mut self, post: &ToolPostProcess) {
        let at = |key: &'static str| [IssueKey::Key("postProcess"), IssueKey::Key(key)];
        self.count(&at("number"), post.number, REGISTER);
        self.count(&at("diameterOffset"), post.diameter_offset, REGISTER);
        self.count(&at("lengthOffset"), post.length_offset, REGISTER);
        self.count(&at("turret"), post.turret, REGISTER);
        self.optional_text(&at("comment"), post.comment.as_ref());
    }

    /// A library tool's source: imported from Autodesk Fusion or a native library, its record JSON
    /// of at most 50 levels.
    fn source(&mut self, source: &ToolSource) {
        let at = |key: &'static str| [IssueKey::Key("source"), IssueKey::Key(key)];
        if source.format == ToolSourceFormat::Program {
            self.issue(&at("format"), UNSUPPORTED);
        }
        self.optional_text(&at("fileName"), source.file_name.as_ref());
        if source.raw.as_ref().is_some_and(|raw| !is_json(&JsonValue::Object(raw.clone()))) {
            self.issue(&at("raw"), "must be a JSON object or unknown.");
        }
    }

    /// The physical rules of a tool of a sound shape: consistent dimensions, and a probe profile
    /// only on a probe.
    fn physics(&mut self, tool: &Tool) {
        let g = &tool.geometry;
        let at = |key: &'static str| [IssueKey::Key("geometry"), IssueKey::Key(key)];
        for (key, length) in [
            ("fluteLength", g.flute_length),
            ("bodyLength", g.body_length),
            ("shoulderLength", g.shoulder_length),
        ] {
            if exceeds(length, g.overall_length) {
                self.issue(&at(key), "exceeds overallLength.");
            }
        }
        if exceeds(g.tip_diameter, tool.diameter) {
            self.issue(&at("tipDiameter"), "exceeds the cutting diameter.");
        }
        // A radius mill's corner is concave, rounding over outside its tip diameter, so its
        // radius may exceed half of it (a round-over bit: an 8 mm radius on a 0.7 mm tip).
        if tool.kind != ToolKind::RadiusMill
            && exceeds(g.corner_radius, tool.diameter.map(|diameter| diameter / 2.0))
        {
            self.issue(&at("cornerRadius"), "exceeds half the cutting diameter.");
        }
        if exceeds(g.thread_pitch_min, g.thread_pitch_max) {
            self.issue(&at("threadPitchMin"), "exceeds threadPitchMax.");
        }
        if tool.probe.is_some() && !is_probe(tool) {
            self.issue(&[IssueKey::Key("probe")], "must be unknown unless the tool is a probe.");
        }
    }
}

pub(super) const GEOMETRY_TOLERANCE: f64 = 0.00001;

pub(super) fn exceeds(value: Option<f64>, limit: Option<f64>) -> bool {
    matches!((value, limit), (Some(value), Some(limit)) if value > limit + GEOMETRY_TOLERANCE)
}

/// A value read as a stored tool: as its type reads it, then of a sound shape
/// (`Tool::shape_issues`); else why not, the first issue.
pub fn read_tool(value: &JsonValue) -> Result<Tool, String> {
    let tool = Tool::deserialize(value).map_err(|error| error.to_string())?;
    match tool.shape_issues().first() {
        Some(issue) => Err(tool_issue_message(issue)),
        None => Ok(tool),
    }
}

/// The first of `issues`' messages, as a validation error.
pub(super) fn first_issue(issues: &[ToolIssue]) -> Result<(), Invalid> {
    match issues.first() {
        Some(issue) => Err(Invalid::new(tool_issue_message(issue))),
        None => Ok(()),
    }
}

impl Tool {
    /// The bundled model the tool is drawn with ("/models/….glb", by its path under the assets),
    /// when it has one.
    pub fn model_ref(&self) -> Option<crate::models::model::ModelRef> {
        let model = self.model.as_deref().filter(|model| model.starts_with("/models/"))?;
        Some(crate::models::model::ModelRef::Bundled { path: model.trim_start_matches('/').to_owned() })
    }

    /// The issues of its shape, as a stored tool: its version, its text, lengths, counts, picture
    /// and model, its presets' ids, its source. Physically inconsistent vendor data has none.
    pub fn shape_issues(&self) -> Vec<ToolIssue> {
        let mut check = Check::default();
        let key = |key: &'static str| [IssueKey::Key(key)];
        if self.schema_version != TOOL_SCHEMA_VERSION {
            check.issue(&key("schemaVersion"), UNSUPPORTED);
        }
        check.required_text(&key("id"), &self.id);
        check.required_text(&key("name"), &self.name);
        check.required_text(&key("kind"), self.kind.name());
        check.measure(&key("diameter"), self.diameter, (0.000001, 1000.0));
        check.count(&key("flutes"), self.flutes, (1, 100));
        check.texts(
            &[],
            &[
                ("vendor", self.vendor.as_ref()),
                ("productId", self.product_id.as_ref()),
                ("productLink", self.product_link.as_ref()),
                ("vendorDescription", self.vendor_description.as_ref()),
                ("material", self.material.as_ref()),
                ("grade", self.grade.as_ref()),
                ("coating", self.coating.as_ref()),
                ("notes", self.notes.as_ref()),
            ],
        );
        if self.image.as_ref().is_some_and(|image| utf16_length(image) > TOOL_IMAGE_LIMIT || !is_image(image))
        {
            check.issue(&key("image"), IMAGE);
        }
        if self.model.as_ref().is_some_and(|model| utf16_length(model) > TOOL_MODEL_LIMIT || !is_model(model))
        {
            check.issue(&key("model"), MODEL);
        }
        check.geometry(&self.geometry);
        if let Some(holder) = &self.holder {
            check.holder(holder);
        }
        check.segments(&[IssueKey::Key("shaft"), IssueKey::Key("segments")], &self.shaft.segments);
        check.presets(&self.presets);
        check.post_process(&self.post_process);
        if let Some(source) = &self.source {
            check.source(source);
        }
        check.issues
    }

    /// Every issue it has as a saved tool: its shape's, then, where its shape is sound, the
    /// physical rules'.
    pub fn issues(&self) -> Vec<ToolIssue> {
        let mut check = Check { issues: self.shape_issues() };
        if check.issues.is_empty() {
            check.physics(self);
        }
        check.issues
    }

    /// Every rule a saved tool must meet; the first issue's message.
    pub fn validate(&self) -> Result<(), Invalid> {
        first_issue(&self.issues())
    }
}
