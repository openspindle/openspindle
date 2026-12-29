//! Diagnostics (P19): what the compiler and the rules found in the selected setup's program, for
//! the Job page and the listing, and the fixes and Show the rule results card offers.

use std::collections::BTreeMap;
use std::sync::Arc;

use openspindle_app::{AppState, Command, Dialog, PrepareCmd, SelectMode, ShellCmd, ToolsCmd};
use openspindle_ports::{
    DiagnosticAction, DiagnosticSubject, ItemRef, SetupId, ToolpathData, ToolpathDiagnostic,
};

use super::action;
use super::reason_words::reason_text;
use crate::IconId;
use crate::format::number_text;
use crate::vm::{ActionVm, IssueLineVm, IssueVm, Severity};

pub(super) type DiagnosticLines = BTreeMap<u32, Severity>;

/// The selected program's diagnostics as view models, errors first, and the lines they mark.
pub(super) struct Diagnostics {
    pub(super) list: Arc<Vec<IssueVm>>,
    pub(super) lines: Arc<DiagnosticLines>,
}

/// The diagnostics for the program they came with and its references' as they were, made once
/// per pair.
#[derive(Default)]
pub(super) struct DiagnosticsMemo(Option<(Arc<ToolpathData>, Arc<[ToolpathDiagnostic]>, Diagnostics)>);

impl DiagnosticsMemo {
    /// The selected setup's diagnostics, the same `Arc`s while its program and its references'
    /// diagnostics are the same.
    pub(super) fn get(&mut self, state: &AppState) -> Diagnostics {
        let Some((slot, data)) = state.selected_toolpath().and_then(|slot| Some((slot, slot.ready()?)))
        else {
            self.0 = None;
            return Diagnostics { list: Arc::default(), lines: Arc::default() };
        };
        if let Some((held, references, memo)) = &self.0
            && Arc::ptr_eq(held, data)
            && Arc::ptr_eq(references, &slot.references)
        {
            return Diagnostics { list: Arc::clone(&memo.list), lines: Arc::clone(&memo.lines) };
        }
        let mut list: Vec<IssueVm> = slot
            .diagnostics()
            .map(|d| {
                let mut issue = IssueVm::new(d.level.into(), reason_text(&d.message));
                issue.line = d.line.map(|line| IssueLineVm {
                    line,
                    label: format!("Line {}", number_text(Some(f64::from(line)), 0)),
                });
                issue
            })
            .collect();
        // Errors first, each level in the compiler's order.
        list.sort_by_key(|d| std::cmp::Reverse(d.severity));
        let mut lines = DiagnosticLines::new();
        for d in slot.diagnostics() {
            if let Some(line) = d.line {
                let severity = Severity::from(d.level);
                let worst = lines.get(&line).map_or(severity, |&marked| marked.max(severity));
                lines.insert(line, worst);
            }
        }
        let memo = Diagnostics { list: Arc::new(list), lines: Arc::new(lines) };
        let out = Diagnostics { list: Arc::clone(&memo.list), lines: Arc::clone(&memo.lines) };
        self.0 = Some((Arc::clone(data), Arc::clone(&slot.references), memo));
        out
    }
}

/// "Show": selects what a problem is about, its operation or else its setup, which the 3D view and the inspector then show.
pub(super) fn show(state: &AppState, plate: &SetupId, diagnostic: &ToolpathDiagnostic) -> ActionVm {
    let command = match &diagnostic.subject {
        DiagnosticSubject::Operation { operation } => Command::Prepare(PrepareCmd::Select {
            items: vec![ItemRef::Operation { setup: plate.clone(), operation: operation.clone() }],
            mode: SelectMode::Replace,
        }),
        _ => Command::Prepare(PrepareCmd::ClearSelection),
    };
    action(state, "Show", command)
}

/// What fixes a problem: a change to the setup is its
/// one edit; the others open where the fix is made, or read from the machine. A problem whose
/// fixes are edits of their own (a reference field's, a notice's) offers each.
pub(super) fn fixes(state: &AppState, plate: &SetupId, diagnostic: &ToolpathDiagnostic) -> Vec<ActionVm> {
    let open = |dialog| Command::Shell(ShellCmd::OpenDialog(dialog));
    let Some(fix) = diagnostic.action.as_ref() else {
        return diagnostic
            .fixes
            .iter()
            .map(|fix| action(state, fix.label.clone(), Command::Edit(fix.edit.clone())))
            .collect();
    };
    let one = match fix {
        DiagnosticAction::AssignTool { number } => action(
            state,
            "Assign Tool",
            Command::Tools(ToolsCmd::Assign { setup: plate.clone(), number: *number }),
        ),
        DiagnosticAction::ReadAnchors => {
            action(state, "Read Anchors", Command::Prepare(PrepareCmd::ReadSetupAnchors(plate.clone())))
                .with_icon(IconId::Waypoints)
        }
        DiagnosticAction::ShowHeightMap => action(state, "Show Height Map", open(Dialog::HeightMap)),
        DiagnosticAction::EditOperation { operation } => action(
            state,
            "Edit",
            Command::Prepare(PrepareCmd::Select {
                items: vec![ItemRef::Operation { setup: plate.clone(), operation: operation.clone() }],
                mode: SelectMode::Replace,
            }),
        ),
        DiagnosticAction::ResolveRule { .. } => {
            let Some(fix) = diagnostic.fixes.first() else { return Vec::new() };
            action(state, fix.label.clone(), Command::Edit(fix.edit.clone()))
        }
    };
    vec![one]
}
