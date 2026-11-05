//! The Device Tool card's view model (P09), and the probing flow's Tool Selection.

use super::{ActionVm, HeaderVm, ToolCardVm};

/// The Device page's Tool card: the tool chosen as its tool card (clicking it opens the tool
/// library; the tool the machine holds until another is chosen), and Set Tool Number (without
/// measuring) and Tool Change (the machine's tool change) to it.
#[derive(Clone, Debug, PartialEq)]
pub struct DeviceToolVm {
    /// "Tool", with "Set Tool Number" (SetTool for the chosen tool; none while no tool is chosen or
    /// the machine holds it) and "Tool Change" (ChangeTool for the chosen tool; none while no
    /// tool is chosen) as its actions.
    pub header: HeaderVm,
    /// The tool chosen, else the held one; its click opens the tool library.
    pub card: ToolCardVm,
    /// "Tool Installed" while a manual machine waits in Tool Change for the tool.
    pub installed: Option<ActionVm>,
}

/// A probing flow's Tool Selection step: the tool its run needs as its tool card (clicking it
/// opens the tool library); Next loads it.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolSelectionVm {
    pub card: ToolCardVm,
    /// "Tool Installed" while a manual machine waits in Tool Change for the tool.
    pub installed: Option<ActionVm>,
}
