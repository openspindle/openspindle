//! An operation editor's words: each parameter's label and the hint its label explains it by, and
//! each choice's label, by key. The adapters send the rows as values only.

use openspindle_ports::{
    ChoiceKey, ChoiceTarget, OperationParam, OutlineTargetKind, ParamChoice, ParamKey, Probe3dAxes,
    Probe3dCorner, RectangularFeatureKind, StockSide,
};

/// A parameter's label, as its row names it.
pub(crate) fn param_label(key: &ParamKey) -> &'static str {
    match key {
        ParamKey::FilePark => "Park After Machining",
        ParamKey::ProbingStrategy => "Strategy",
        ParamKey::ProbingProbe => "Probe",
        ParamKey::SingleSurfaceProbeTravel | ParamKey::InspectionProbeTravel => "Probe Travel",
        ParamKey::SingleSurfaceClearance | ParamKey::GridClearance | ParamKey::InspectionClearance => {
            "Clearance Height"
        }
        ParamKey::SingleSurfaceCenter => "Center",
        ParamKey::SingleSurfaceOverrideWcs | ParamKey::OriginOverrideWcs => "Override WCS",
        ParamKey::GridFit => "Fit Grid",
        ParamKey::GridWidth => "Width",
        ParamKey::GridDepth => "Depth",
        ParamKey::GridColumns => "X Probe Points",
        ParamKey::GridRows => "Y Probe Points",
        ParamKey::GridReview => "Review After Probing",
        ParamKey::OutlineTarget => "Trace",
        ParamKey::OutlineEdges => "Edges",
        ParamKey::OutlineEdge(_) => "Edge",
        ParamKey::OutlineStockOutline => "Stock Outline",
        ParamKey::OutlineTravelZ => "Machine Z",
        ParamKey::OutlineFeed => "Trace Feed",
        ParamKey::OutlinePause => "Pause After Tracing",
        ParamKey::OriginCorner => "Corner",
        ParamKey::OriginDatum => "Datum",
        ParamKey::OriginAxes => "Axes",
        ParamKey::OriginDistanceX => "Distance X",
        ParamKey::OriginDistanceY => "Distance Y",
        ParamKey::OriginDepth | ParamKey::InspectionDepth => "Probe Depth",
        ParamKey::InspectionEdge => "Edge",
        ParamKey::InspectionFeature => "Feature",
        ParamKey::InspectionPoints => "Points",
        ParamKey::InspectionSpan => "Span",
        ParamKey::InspectionSizeX => "Size X",
        ParamKey::InspectionSizeY => "Size Y",
        ParamKey::InspectionPointsPerSide => "Points per Side",
        ParamKey::InspectionApproach => "Approach",
        ParamKey::InspectionOvertravel => "Overtravel",
        ParamKey::InspectionFeed => "Probe Feed",
        ParamKey::InspectionTolerance => "Tolerance",
        ParamKey::PlacementReference => "Relative to",
        ParamKey::PlacementX => "X",
        ParamKey::PlacementY => "Y",
        ParamKey::PlacementZ => "Z",
        ParamKey::PlacementPick => "Start",
        ParamKey::Pcb(option) => pcb_label(option),
    }
}

/// What a parameter's label explains in its tooltip: what the parameter is, then what its
/// machine notes of it; None for a label that says it all.
pub(crate) fn param_hint(param: &OperationParam) -> Option<String> {
    let said = hint(param);
    match (said, &param.note) {
        (Some(said), Some(note)) => Some(format!("{said} {note}")),
        (said, note) => said.or_else(|| note.clone()),
    }
}

/// What the parameter is, as its label's tooltip says it.
fn hint(param: &OperationParam) -> Option<String> {
    let hint = match &param.key {
        ParamKey::FilePark => "Moves to the machine's clearance position at the end of the program.",
        ParamKey::SingleSurfaceProbeTravel => {
            "How far the probe searches down before the machine alarms. After a probe change, or the travel to an anchor, it starts near the top of Z travel."
        }
        ParamKey::SingleSurfaceClearance => "Lift above the probed surface once work Z is set.",
        ParamKey::SingleSurfaceCenter => {
            "Places the probe over the middle of the setup's cuts, or of its stock without machining."
        }
        ParamKey::SingleSurfaceOverrideWcs | ParamKey::OriginOverrideWcs => {
            "Sets the work offset (G54) to what the probing finds."
        }
        ParamKey::GridFit => "Sizes the grid to the setup's cuts, or to its stock without machining.",
        ParamKey::GridReview => "Pauses after probing to check the measured height map.",
        ParamKey::OutlineTarget => {
            "Traces the rectangle the setup's machining cuts, or chosen edges of the stock and fixtures."
        }
        ParamKey::OutlineStockOutline => "Traces the stock's four top edges.",
        ParamKey::OutlineTravelZ => {
            "Absolute machine Z the probe traces at, clear of the stock and fixtures."
        }
        ParamKey::OutlineFeed => "How fast the probe's laser follows the outline.",
        ParamKey::OutlinePause => {
            "Pauses after the trace to check the outline against the stock and fixtures."
        }
        ParamKey::OriginDatum => "The corner or vertical edge of the stock or part that is touched.",
        ParamKey::OriginDistanceX | ParamKey::OriginDistanceY => {
            let name = if param.key == ParamKey::OriginDistanceX { "X" } else { "Y" };
            return Some(format!(
                "How far in {name} the probe moves out from where it starts, then comes down and touches back: past a corner's side, or a boss's, which takes more than half the boss plus the ball's radius. A pocket's centring searches this far each way."
            ));
        }
        ParamKey::OriginDepth | ParamKey::InspectionDepth => {
            "How far below the top, which the probe touches first, it touches the sides."
        }
        ParamKey::InspectionEdge => "The edge whose straightness and angle are measured.",
        ParamKey::InspectionFeature => {
            "A boss is touched from outside its sides, a pocket from inside its walls."
        }
        ParamKey::InspectionPoints => "How many points along the edge the probe touches.",
        ParamKey::InspectionSpan => {
            "How far along the edge the points spread, centred where the inspection starts."
        }
        ParamKey::InspectionSizeX => "The rectangle's nominal size in X.",
        ParamKey::InspectionSizeY => "The rectangle's nominal size in Y.",
        ParamKey::InspectionPointsPerSide => "Touches on each side: 2 also measure squareness.",
        ParamKey::InspectionApproach => {
            "How far outside the edge each touch starts; it searches as far inside it."
        }
        ParamKey::InspectionOvertravel => {
            "How far beyond each nominal side the touches start; they search as far past it."
        }
        ParamKey::InspectionFeed => {
            "The fast touch's feed, and the probe's way down beside each side; the slow touch is the machine's own."
        }
        ParamKey::InspectionProbeTravel => {
            "How far the probe searches down for the top before the machine alarms."
        }
        ParamKey::InspectionClearance => "How far above the top the probe travels between touches.",
        ParamKey::InspectionTolerance => {
            "A result within it passes; empty, the result shows no Pass or Fail."
        }
        ParamKey::PlacementReference if param.choices.iter().any(|choice| choice.factory) => {
            "The machine's anchors are at their factory places, not read from the machine."
        }
        _ => return None,
    };
    Some(hint.to_owned())
}

/// A choice as its select names it: by the name of what it chooses, else by its value.
pub(crate) fn choice_label(choice: &ParamChoice) -> String {
    if let Some(name) = &choice.name {
        return name.clone();
    }
    match &choice.value {
        ChoiceKey::OutlineTarget(OutlineTargetKind::Toolpath) => "Toolpath Bounds".to_owned(),
        ChoiceKey::OutlineTarget(OutlineTargetKind::Edges) => "Edges".to_owned(),
        ChoiceKey::Target(target) => target_label(*target).to_owned(),
        ChoiceKey::ProbePosition => "Probe Position".to_owned(),
        ChoiceKey::Anchor(_) => "Unavailable Anchor".to_owned(),
        ChoiceKey::Geometry(_) => "Missing edge".to_owned(),
        ChoiceKey::Strategy(id) => id.label().to_owned(),
        ChoiceKey::Pcb(value) => pcb_choice_label(value).map_or_else(|| value.clone(), str::to_owned),
        ChoiceKey::Tool(id) => id.clone(),
    }
}

/// A flow's or an operation's corner, axes, stock side or feature, as its choice names it.
pub(crate) fn target_label(target: ChoiceTarget) -> &'static str {
    match target {
        ChoiceTarget::Corner(corner) => corner_label(corner),
        ChoiceTarget::Axes(axes) => axes_label(axes),
        ChoiceTarget::Edge(side) => side_label(side),
        ChoiceTarget::Feature(feature) => feature_label(feature),
    }
}

pub(crate) fn corner_label(corner: Probe3dCorner) -> &'static str {
    match corner {
        Probe3dCorner::FrontLeft => "Front Left",
        Probe3dCorner::FrontRight => "Front Right",
        Probe3dCorner::BackLeft => "Back Left",
        Probe3dCorner::BackRight => "Back Right",
    }
}

pub(crate) fn axes_label(axes: Probe3dAxes) -> &'static str {
    match axes {
        Probe3dAxes::Xy => "X and Y",
        Probe3dAxes::X => "X Only",
        Probe3dAxes::Y => "Y Only",
    }
}

pub(crate) fn feature_label(feature: RectangularFeatureKind) -> &'static str {
    match feature {
        RectangularFeatureKind::Boss => "Boss",
        RectangularFeatureKind::Pocket => "Pocket",
    }
}

pub(crate) fn side_label(side: StockSide) -> &'static str {
    match side {
        StockSide::Front => "Front",
        StockSide::Back => "Back",
        StockSide::Left => "Left",
        StockSide::Right => "Right",
    }
}

/// A PCB operation's select's choice, as its select names it.
fn pcb_choice_label(value: &str) -> Option<&'static str> {
    Some(match value {
        "front" => "Front",
        "back" => "Back (Mirrored)",
        "drill" => "Drill",
        "mill" => "Mill",
        _ => return None,
    })
}

/// A PCB operation's option, as its editor names it.
fn pcb_label(option: &str) -> &'static str {
    match option {
        "zsafe" => "Travel Clearance",
        "zchange" => "Tool Change Height (Work Coordinates)",
        "zwork" | "maskDepth" | "zdrill" | "zcut" => "Depth",
        "millDiameter" | "maskDiameter" => "Effective Tool Diameter",
        "isolationWidth" => "Minimum Clearance",
        "millFeed" | "maskFeed" | "milldrillFeed" | "cutFeed" => "Feed Rate",
        "millVertfeed" | "maskVertfeed" | "drillFeed" | "cutVertfeed" => "Plunge Feed",
        "millSpeed" | "maskSpeed" | "drillSpeed" | "cutSpeed" => "Spindle Speed",
        "maskStepover" => "Stepover",
        "maskPasses" => "Passes",
        "maskEdgePasses" => "Edge Passes",
        "maskLeadRadius" => "Lead-in/out Radius",
        "drillMethod" => "Method",
        "milldrillDiameter" | "cutterDiameter" => "Tool Diameter",
        "milldrillInfeed" | "cutInfeed" => "Depth per Pass",
        "drillSide" | "cutSide" => "Machine from",
        "bridges" => "Holding Tab Width (0 Disables)",
        "bridgesnum" => "Holding Tab Count",
        "zbridges" => "Holding Tab Top",
        "mirrorAxis" => "Back-side Flip Axis X",
        "zeroStart" => "Shift project to zero (otherwise preserve KiCad origin)",
        _ => "",
    }
}
