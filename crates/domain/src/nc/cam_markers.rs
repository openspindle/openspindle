//! The markers a CAM writes in the comments of its programs.

use std::collections::BTreeMap;

use openspindle_machine_contract::primitives::{has_control_character, utf16_length};
use serde::{Deserialize, Serialize};

use crate::stock::stock::Stock;
use openspindle_nc::numbers::trim_space;

/// How a program describes one of its tools, as its CAM wrote it: what a library tool for its
/// number must be. Unknown values are None.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgramTool {
    pub number: i64,
    /// The CAM's name for the tool: "Spiral O Metal 3.175*12mm".
    pub name: Option<String>,
    /// Millimetres.
    pub diameter: Option<f64>,
    pub flute_length: Option<f64>,
    /// A tool kind as tool libraries name them: "flat end mill".
    pub kind: Option<String>,
    /// The vendor's product ID and the vendor, where the CAM wrote them.
    pub product_id: Option<String>,
    pub vendor: Option<String>,
}

/// The toolpaths a program's lines start, by the index of the line that starts each.
pub type ProgramToolpaths = BTreeMap<usize, String>;

/// The tools a program describes, by number.
pub type ProgramTools = BTreeMap<i64, ProgramTool>;

/// Reads the tools a program's lines describe (`CamMarkers::tools`).
pub type ReadProgramTools = fn(&[String]) -> Option<ProgramTools>;

/// The markers a CAM writes in the comments of the programs it makes: where its toolpaths start
/// and what they are called, the stock a program is for and the tools it uses. A machine's machine definition
/// reads those of the CAM made for its machine.
#[derive(Debug, Clone, Copy)]
pub struct CamMarkers {
    /// The toolpaths the lines start, by the index of the line that starts each, with its name.
    /// None when the lines mark no toolpath start, and headings in comments name toolpaths
    /// instead.
    pub toolpaths: fn(&[String]) -> Option<ProgramToolpaths>,
    /// The stock the lines describe (lines, file name); None when they describe none, or none
    /// that makes a valid stock.
    pub stock: fn(&[String], &str) -> Option<Stock>,
    /// The tools the lines describe, by number; None when they describe none this way. Ordered
    /// by number, where the map keeps them in the order the lines describe them.
    pub tools: Option<ReadProgramTools>,
}

/// A toolpath's name from a CAM as sections show it: trimmed, at most 160 characters and without
/// control characters; None otherwise.
pub fn cam_label(value: Option<&str>) -> Option<String> {
    let text = trim_space(value?);
    (!text.is_empty() && utf16_length(text) <= 160 && !has_control_character(text)).then(|| text.to_owned())
}
