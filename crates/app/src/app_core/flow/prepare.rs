//! A flow's preview and its run's program: made off the UI thread, one at a time, and kept up to
//! date with the draft and where the probe is.

use super::*;
use openspindle_ports::FlowReason;

impl Core {
    /// Makes the flow's preview again when the document, the draft or the step changed, or the
    /// probe (or the picked point it is to move to) moved more than `PREVIEW_MOVE` and the
    /// machine is Idle: never while it jogs, which keeps the last one on show. While connected
    /// only, one at a time, the latest winning. Not once the run has ended: it keeps what it
    /// showed. True when it changed what the flow shows.
    pub(super) fn flow_preview_follow(&mut self) -> bool {
        let Some(flow) = &self.state.prepare.flow else { return false };
        if matches!(flow.run, FlowRun::Done(_)) {
            return false;
        }
        let snapshot = &self.state.machine.snapshot;
        let plate = flow.subject.setup();
        let from = snapshot
            .is_connected()
            .then(|| match flow.picked_machine {
                Some(_) => flow.picked,
                None => probe_on_table(&self.state, plate),
            })
            .flatten();
        let Some(from) = from else {
            // Nothing until connected.
            let shown = flow.preview.data.is_some() || flow.preview.key.is_some();
            if shown && let Some(flow) = &mut self.state.prepare.flow {
                flow.preview.data = None;
                flow.preview.key = None;
            }
            return shown;
        };
        let doc = &self.state.workspace.placed;
        let at_rest = snapshot.telemetry.as_ref().is_some_and(|t| t.state == MachineState::Idle);
        let current = flow.preview.key.as_ref().is_some_and(|key| {
            let moved = (0..3).any(|axis| (key.from[axis] - from[axis]).abs() > PREVIEW_MOVE);
            key.doc.same(doc) && key.draft == flow.draft && key.step == flow.step && !(moved && at_rest)
        });
        if current || flow.preview.making {
            return false;
        }
        let key = PreviewKey { doc: doc.clone(), draft: flow.draft.clone(), step: flow.step, from };
        let (id, subject) = (flow.id, flow.subject.clone());
        if let Some(flow) = &mut self.state.prepare.flow {
            flow.preview.key = Some(key.clone());
            flow.preview.making = true;
        }
        let engine = self.services.workspace.clone();
        let inbox = self.inbox.clone();
        self.spawn(async move {
            let made = tokio::task::spawn_blocking(move || {
                engine
                    .interactive_preview(&key.doc, &subject, &key.draft, key.from)
                    .map_err(|refusal| refusal.reason)
            })
            .await
            .unwrap_or_else(|error| Err(error.to_string().into()));
            inbox.post(Event::Done(Box::new(move |core| core.flow_previewed(id, made)))).await;
        });
        false
    }

    /// A preview made: the flow's latest, unless the flow is another one by now.
    pub(super) fn flow_previewed(&mut self, id: u64, made: Result<Arc<ToolpathData>, Reason>) {
        let Some(flow) = &mut self.state.prepare.flow else { return };
        if flow.id != id {
            return;
        }
        flow.preview.making = false;
        flow.preview.data = match made {
            Ok(data) => Some(data),
            Err(reason) => {
                log::debug!("no preview for the interactive run: {reason:?}");
                None
            }
        };
    }

    /// While on the Run step: compiles and checks the program for the flow as it is, once per
    /// document, draft and connection (never retried); without a connection there is none.
    pub(super) fn flow_compile_follow(&mut self) -> bool {
        let Some(flow) = &self.state.prepare.flow else { return false };
        if flow.step_kind() != Some(StepKind::Run) || matches!(flow.run, FlowRun::Done(_)) {
            return false;
        }
        let key = compile_key(&self.state, flow);
        if flow.compiled.as_ref().is_some_and(|compiled| compiled.same(&key)) {
            return false;
        }
        let (id, subject) = (flow.id, flow.subject.clone());
        let touches = flow.spec.run == FlowRunMode::Touches;
        let connected = self.state.machine.snapshot.is_connected();
        if let Some(flow) = &mut self.state.prepare.flow {
            flow.compiled = Some(key.clone());
            flow.run = if connected { FlowRun::Compiling } else { FlowRun::Idle };
        }
        if !connected {
            return true;
        }
        let engine = self.services.workspace.clone();
        if touches {
            // Its touches, which nothing compiles: the machine takes each as a command.
            let inbox = self.inbox.clone();
            self.spawn(async move {
                let (doc, draft) = (key.doc.clone(), key.draft.clone());
                let made = tokio::task::spawn_blocking(move || {
                    engine.interactive_touches(&doc, &subject, &draft).map_err(|refusal| refusal.reason)
                })
                .await
                .unwrap_or_else(|error| {
                    log::error!("making an interactive run's touches stopped: {error}");
                    Err(FlowReason::TouchesNotMade.into())
                });
                let run = match made {
                    Ok(touches) => FlowRun::Touches { touches, connection: key.connection.clone() },
                    Err(reason) => FlowRun::Refused(reason),
                };
                inbox.post(Event::Done(Box::new(move |core| core.flow_compiled(id, key, run)))).await;
            });
            return true;
        }
        let machine = self.services.machine.clone();
        let inbox = self.inbox.clone();
        self.spawn(async move {
            let (doc, draft) = (key.doc.clone(), key.draft.clone());
            let compiled = tokio::task::spawn_blocking(move || {
                engine.interactive_program(&doc, &subject, &draft).map_err(|refusal| refusal.reason)
            })
            .await
            .unwrap_or_else(|error| {
                log::error!("compiling an interactive run stopped: {error}");
                Err(FlowReason::NotCompiled.into())
            });
            let run = match compiled {
                Err(reason) => FlowRun::Refused(reason),
                Ok(program) => match machine.prepare(program.source.clone(), None).await {
                    Ok(prepared) => match prepared.as_ref() {
                        PrepareResult::Prepared { .. } => {
                            FlowRun::Ready { program, connection: key.connection.clone() }
                        }
                        // The dialect's message names the line itself.
                        PrepareResult::Refused { error, .. } => FlowRun::Refused(error.clone().into()),
                    },
                    Err(error) => FlowRun::Refused(error.to_string().into()),
                },
            };
            inbox.post(Event::Done(Box::new(move |core| core.flow_compiled(id, key, run)))).await;
        });
        true
    }

    /// A compile's result; dropped when the flow moved on since.
    pub(super) fn flow_compiled(&mut self, id: u64, key: CompileKey, run: FlowRun) {
        let Some(flow) = &mut self.state.prepare.flow else { return };
        let current = flow.id == id && flow.compiled.as_ref().is_some_and(|compiled| compiled.same(&key));
        if current && matches!(flow.run, FlowRun::Compiling) {
            flow.run = run;
        }
    }
}

/// What the flow's program is compiled for now.
pub(super) fn compile_key(state: &AppState, flow: &Flow) -> CompileKey {
    CompileKey {
        doc: state.workspace.placed.clone(),
        draft: flow.draft.clone(),
        connection: state.machine.snapshot.connection.id.clone(),
    }
}

/// Whether the flow's run may still be on the machine: its Run task not yet answered, or its job
/// active.
pub(super) fn run_in_hand(state: &AppState, flow: &Flow) -> bool {
    if matches!(flow.run, FlowRun::Touching(_)) {
        return true;
    }
    let FlowRun::Running { request, task, .. } = &flow.run else { return false };
    let sending = state.tasks.iter().any(|record| record.id == *task && record.status == TaskStatus::Running);
    let job = state.machine.snapshot.job.as_ref().is_some_and(|job| job.id == *request && job.is_active());
    sending || job
}
