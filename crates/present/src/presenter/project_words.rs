//! Why the project, its setups or a pick in them refuse a change now, or what a change did, as views say it.

use openspindle_ports::ProjectReason;

/// A project reason as a sentence.
pub(crate) fn project_text(reason: &ProjectReason) -> String {
    match reason {
        ProjectReason::PickInFront => "Pick with the project in front.".to_owned(),
        ProjectReason::PickOnPositionStep => "Pick on the interactive run's Position step.".to_owned(),
        ProjectReason::PickOnChooseStep => {
            "Pick what it probes on the interactive run's Choose step.".to_owned()
        }
        ProjectReason::NothingPicked => "Nothing is being picked.".to_owned(),
        ProjectReason::SetupPlacesNothing => "The setup places nothing.".to_owned(),
        ProjectReason::NoLongerOnSetup => "It is no longer on the setup.".to_owned(),
        ProjectReason::ClickAPoint => "Click one of the points.".to_owned(),
        ProjectReason::NotRelated => "It is not placed by a relation.".to_owned(),
        ProjectReason::ConstraintGone => "That constraint is no longer there.".to_owned(),
        ProjectReason::RelationChanged => "Its relation changed.".to_owned(),
        ProjectReason::ModelGone => "That model is no longer there.".to_owned(),
        ProjectReason::NoTouchPoint => "It has no point to touch with.".to_owned(),
        ProjectReason::PathsNotReady => "The operation's paths are not ready yet.".to_owned(),
        ProjectReason::PathGone => "That path is no longer in the operation's toolpath.".to_owned(),
        ProjectReason::ClickCornerOrEdge => {
            "Click a corner or vertical edge of the stock or part.".to_owned()
        }
        ProjectReason::ClickEdge => "Click an edge of the stock or a fixture.".to_owned(),
        ProjectReason::NoTracedEdges => "The operation does not trace edges.".to_owned(),
        ProjectReason::LibraryModelGone => "This model is no longer in the Models library.".to_owned(),
        ProjectReason::Saving => "The project is being saved.".to_owned(),
        ProjectReason::FileDialogOpen => "A file dialog is open.".to_owned(),
        ProjectReason::DocumentNotOpen => "That document is not open.".to_owned(),
        ProjectReason::Opening => "A project is being opened.".to_owned(),
        ProjectReason::ModelKept => "A model is kept in the Models library as it is changed.".to_owned(),
        ProjectReason::NothingToUndo => "Nothing to undo.".to_owned(),
        ProjectReason::NothingToRedo => "Nothing to redo.".to_owned(),
        ProjectReason::NewerChanges => {
            "Newer changes follow this one. Undo them first with Edit › Undo.".to_owned()
        }
        ProjectReason::NoLinesRun => "The program has no lines that run.".to_owned(),
        ProjectReason::SelectSetupFirst => "Select a setup first.".to_owned(),
        ProjectReason::NothingToMachine => "The setup has nothing to machine.".to_owned(),
        ProjectReason::EditFailed => "The edit failed unexpectedly; nothing changed.".to_owned(),
        ProjectReason::SelectToMove => "Select a fixture, the stock or the part to move it.".to_owned(),
        ProjectReason::FileDialogDuringJob => "Finish or stop the job before choosing a file.".to_owned(),
        ProjectReason::AddSetupFirst => "Add a setup first.".to_owned(),
        ProjectReason::NoToolChange => "No tool change is waiting.".to_owned(),
        ProjectReason::Removed { name } => format!("Removed {name}."),
        ProjectReason::Moved { name, to } => format!("Moved {name} to {to}."),
        ProjectReason::Saved { name } => format!("Saved {}.", name.as_deref().unwrap_or("the project")),
        ProjectReason::WorkOriginAt { x, y } => {
            format!("Work X0 Y0 is at machine X{} Y{}.", millimetres(*x), millimetres(*y))
        }
        ProjectReason::Unread { error } => format!("The project could not be read: {error}"),
        ProjectReason::NewUnread { error } => format!("The new project could not be read: {error}"),
        ProjectReason::OpenFailed { error } => format!("Could not open the project: {error}"),
        ProjectReason::SaveFailed { error } => format!("Could not save the project: {error}"),
        ProjectReason::ModelNotShown { key, message } => format!("Model {key} could not be shown: {message}"),
        ProjectReason::PreferencesUnread { error } => format!("Preferences were not read: {error}"),
        ProjectReason::PreferencesUnsaved { error } => format!("Preferences were not saved: {error}"),
        ProjectReason::SettingUnsaved { error } => format!("This setting could not be saved: {error}"),
    }
}

/// Millimetres to a micrometre, without trailing zeros or −0.
fn millimetres(value: f64) -> String {
    let rounded = (value * 1e6).round() / 1e6;
    match rounded == 0.0 {
        true => "0".to_owned(),
        false => format!("{rounded}"),
    }
}
