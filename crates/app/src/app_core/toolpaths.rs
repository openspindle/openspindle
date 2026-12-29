//! The setups' toolpaths and the models the outline draws, computed in the background.

use openspindle_ports::{FirmwareConfiguration, TimingMachine, ToolpathDiagnostic, ToolpathProvider};

// The core's own types and imports (`Core`, `Event`, the ports and the state).
use super::*;
use openspindle_ports::ModelRef;
use openspindle_ports::composition::NodeOutline;

impl Core {
    /// Starts computing every setup whose plan key changed; forgets setups that left. Every
    /// setup's reference diagnostics, which its key leaves out, are asked again.
    pub(super) fn refresh_toolpaths(&mut self) {
        let doc = self.state.workspace.placed.clone();
        let plates: Vec<SetupId> = self.state.workspace.outline.setups.iter().map(|p| p.id.clone()).collect();
        self.state.toolpaths.retain(|id, _| plates.contains(id));
        for plate in plates {
            let Some(key) = self.services.toolpaths.key(&doc, &plate) else {
                self.state.toolpaths.remove(&plate);
                continue;
            };
            let found = self.services.toolpaths.reference_diagnostics(&doc, &plate);
            let held = self.state.toolpaths.get_mut(&plate);
            let references = unchanged_or(held.as_deref().map(|slot| &slot.references), found);
            let previous = held.as_deref().and_then(ToolpathSlot::latest).cloned();
            if let Some(slot) = held
                && slot.key == key
            {
                slot.references = references;
                continue;
            }
            // A key that came back to the one being computed takes that computation's result.
            let running = self.compute.computing.get(&plate).copied();
            let generation = running.filter(|(running, _)| *running == key).map_or(0, |(_, g)| g);
            self.state.toolpaths.insert(
                plate.clone(),
                ToolpathSlot {
                    key,
                    generation,
                    slot: Slot::Pending,
                    previous,
                    timing: None,
                    timing_source: None,
                    references,
                },
            );
            if running.is_none() {
                self.start_compute(plate, key, doc.clone());
            }
        }
    }

    /// Computes `setup`'s plan `key` on a blocking thread. One runs per setup at a time: a key
    /// that changes meanwhile is computed when it ends.
    pub(super) fn start_compute(&mut self, plate: SetupId, key: PlanKey, doc: WorkspaceDoc) {
        self.compute.generation += 1;
        let generation = self.compute.generation;
        if let Some(slot) = self.state.toolpaths.get_mut(&plate) {
            slot.generation = generation;
        }
        self.compute.computing.insert(plate.clone(), (key, generation));
        let toolpaths = self.services.toolpaths.clone();
        let inbox = self.inbox.clone();
        let plate_id = plate.clone();
        let source = self.timing_source();
        let machine = self.timing_machine();
        self.spawn(async move {
            let task = tokio::task::spawn_blocking(move || {
                toolpaths.compute(&doc, &plate_id).map(|data| {
                    let timing = Arc::new(plan_timing(&*toolpaths, &doc, &plate_id, &data, machine.as_ref()));
                    (data, timing)
                })
            });
            // A computation that panics fails its setup instead of leaving it pending.
            let result = task.await.unwrap_or_else(|error| {
                log::error!("computing a toolpath stopped: {error}");
                Err(ToolpathError::Failed("The toolpath computation failed.".into()))
            });
            inbox.post(Event::Toolpath { setup: plate, key, generation, source, result }).await;
        });
    }

    /// What the connected machine's configuration, as read on this connection, is to time plans
    /// by: its model, connection and revision. None while no machine is connected or its
    /// configuration is not read: plans are timed by their machine's defaults.
    pub(super) fn timing_source(&self) -> Option<String> {
        let (model, configuration) = self.timing_configuration()?;
        Some(format!("{model}|{}|{}", configuration.connection_id, configuration.revision))
    }

    /// The connected machine's model and configuration, as read on this connection.
    fn timing_configuration(&self) -> Option<(&str, &FirmwareConfiguration)> {
        let connection = &self.state.machine.snapshot.connection;
        let device = connection.device.as_ref()?;
        let configuration = self.state.configuration.configuration.as_ref()?;
        let current = connection.id.as_deref() == Some(configuration.connection_id.as_str());
        current.then_some((device.model.as_str(), configuration))
    }

    /// `timing_configuration`, owned, for a background task.
    fn timing_machine(&self) -> Option<(String, FirmwareConfiguration)> {
        self.timing_configuration().map(|(model, configuration)| (model.to_owned(), configuration.clone()))
    }

    /// Times every ready plan again whose timing was made by another configuration than the
    /// connected machine's now (`timing_source`), on a blocking thread; one at a time per setup.
    pub(super) fn retime_toolpaths(&mut self) {
        let source = self.timing_source();
        let stale: Vec<(SetupId, PlanKey, Arc<ToolpathData>)> = self
            .state
            .toolpaths
            .iter()
            .filter(|(plate, slot)| {
                slot.timing_source != source
                    && !self.compute.computing.contains_key(*plate)
                    && !self.compute.retiming.contains_key(*plate)
            })
            .filter_map(|(plate, slot)| Some((plate.clone(), slot.key, Arc::clone(slot.ready()?))))
            .collect();
        if stale.is_empty() {
            return;
        }
        let machine = self.timing_machine();
        let doc = self.state.workspace.placed.clone();
        for (plate, key, data) in stale {
            self.compute.retiming.insert(plate.clone(), (key, source.clone()));
            let toolpaths = self.services.toolpaths.clone();
            let inbox = self.inbox.clone();
            let (machine, doc, source) = (machine.clone(), doc.clone(), source.clone());
            self.spawn(async move {
                let plate_id = plate.clone();
                let task = tokio::task::spawn_blocking(move || {
                    let machine =
                        machine.as_ref().map(|(model, configuration)| TimingMachine { model, configuration });
                    let timing = toolpaths.timing(&doc, &plate_id, &data, machine)?;
                    machine_timing(&data, &timing).map(Arc::new)
                });
                let timing = task.await.unwrap_or_else(|error| {
                    log::error!("timing a toolpath stopped: {error}");
                    None
                });
                inbox.post(Event::Retimed { setup: plate, key, source, timing }).await;
            });
        }
    }

    /// A plan timed again: its slot takes the timing while the plan is still the setup's.
    pub(super) fn retimed(
        &mut self,
        plate: SetupId,
        key: PlanKey,
        source: Option<String>,
        timing: Option<Arc<PlanTiming>>,
    ) {
        self.compute.retiming.remove(&plate);
        let Some(slot) = self.state.toolpaths.get_mut(&plate) else { return };
        if slot.key != key || slot.ready().is_none() {
            return;
        }
        // A plan that cannot be timed so keeps the timing it has, and is not tried again.
        slot.timing_source = source;
        let Some(timing) = timing else { return };
        slot.timing = Some(Arc::clone(&timing));
        let playback = &mut self.state.job.playback;
        if playback.setup.as_ref() == Some(&plate) && playback.key == Some(key) {
            playback.set_total(timing.total_s);
        }
    }

    pub(super) fn toolpath_done(
        &mut self,
        plate: SetupId,
        key: PlanKey,
        generation: u64,
        source: Option<String>,
        result: Result<(Arc<ToolpathData>, Arc<PlanTiming>), ToolpathError>,
    ) {
        self.compute.computing.remove(&plate);
        let Some(slot) = self.state.toolpaths.get_mut(&plate) else { return };
        if slot.key != key || slot.generation != generation {
            // Stale: the setup's key changed meanwhile. Compute the current one.
            if slot.slot.is_pending() {
                let current = slot.key;
                let doc = self.state.workspace.placed.clone();
                self.start_compute(plate, current, doc);
            }
            return;
        }
        match result {
            Ok((data, _)) if data.key != key => {
                log::warn!("setup {plate}: the plan came back as {:?}, not {key:?}", data.key);
                slot.slot = Slot::Failed("The toolpath does not match the setup.".into());
            }
            Ok((data, timing)) => {
                slot.slot = Slot::Ready(data);
                slot.previous = None;
                slot.timing = Some(timing.clone());
                slot.timing_source = source;
                let playback = &mut self.state.job.playback;
                if playback.setup.as_ref() == Some(&plate) && playback.key == Some(key) {
                    playback.set_total(timing.total_s);
                }
            }
            Err(error) => {
                slot.slot = Slot::Failed(error.to_string());
                slot.previous = None;
            }
        }
    }

    /// Fetches and decodes every model the outline draws that has no slot yet: the meshes of
    /// every node of the setups' assemblies.
    pub(super) fn refresh_models(&mut self) {
        fn meshes(node: &NodeOutline, out: &mut Vec<ModelRef>) {
            // A box has no file: nothing to fetch.
            out.extend(node.mesh.iter().map(|mesh| mesh.source.clone()).filter(|model| !model.is_box()));
            for child in &node.children {
                meshes(child, out);
            }
        }
        let outline = self.state.workspace.outline.clone();
        let mut drawn = Vec::new();
        for root in outline.setups.iter().filter_map(|plate| plate.assembly.root.as_ref()) {
            meshes(root, &mut drawn);
        }
        let keys = drawn
            .into_iter()
            // The models the library tools are drawn with.
            .chain(outline.tools.iter().filter_map(|tool| tool.model_ref()))
            // The models of the open fixtures' documents.
            .chain(self.document_model_keys());
        self.fetch_models(keys);
    }

    /// Fetches the models of the open fixtures' documents that have no slot yet (a part's model
    /// just uploaded, a model just chosen).
    pub(super) fn document_models(&mut self) {
        let keys = self.document_model_keys();
        self.fetch_models(keys);
    }

    /// Fetches and decodes each of `keys` that has no slot yet, through the model store: from the
    /// assets, the Models library or the project.
    fn fetch_models(&mut self, keys: impl IntoIterator<Item = ModelRef>) {
        let mut wanted = Vec::new();
        for key in keys {
            if !self.state.models.contains_key(&key) {
                self.state.models.insert(key.clone(), Slot::Pending);
                wanted.push(key);
            }
        }
        for key in wanted {
            let (store, doc) = (self.services.model_store.clone(), self.state.workspace.doc.clone());
            let inbox = self.inbox.clone();
            self.spawn(async move {
                let read = store.read(&doc, &key).await.map_err(|error| error.to_string());
                let result = match read {
                    Ok(bytes) => match tokio::task::spawn_blocking(move || decode_glb(&bytes)).await {
                        Ok(Ok(mesh)) => Ok(Arc::new(mesh)),
                        Ok(Err(error)) => Err(error.to_string()),
                        Err(error) => Err(format!("decoding stopped: {error}")),
                    },
                    Err(error) => Err(error),
                };
                inbox.post(Event::Model { key, result }).await;
            });
        }
    }

    /// The models the open models' documents draw: each fixture's or model's own and its
    /// children's.
    fn document_model_keys(&self) -> Vec<ModelRef> {
        let mut keys = Vec::new();
        for document in &self.state.shell.documents {
            match &document.subject {
                DocumentSubject::Model(id) => {
                    let listed = self.state.model_library.list.iter().flatten();
                    if let Some(model) = listed.into_iter().find(|model| model.id == *id) {
                        let drawn = model.model.root.meshes().into_iter().cloned();
                        keys.extend(drawn.filter(|drawn| !drawn.is_box()));
                    }
                }
                DocumentSubject::Project => {}
            }
        }
        keys
    }

    /// Fetches every picture the outline names that has no slot yet.
    pub(super) fn refresh_images(&mut self) {
        let outline = self.state.workspace.outline.clone();
        let keys = outline.definitions.iter().flat_map(|kit| kit.image.iter());
        let mut wanted = Vec::new();
        for key in keys {
            if !self.state.images.contains_key(key) {
                self.state.images.insert(key.clone(), Slot::Pending);
                wanted.push(key.clone());
            }
        }
        for key in wanted {
            let assets = self.services.assets.clone();
            let inbox = self.inbox.clone();
            self.spawn(async move {
                let result = assets.bytes(&key).await.map_err(|error| error.to_string());
                inbox.post(Event::Image { key, result }).await;
            });
        }
    }
}

/// When each of a new plan's moves starts: as its machine's planner runs them, by `machine`'s
/// configuration or the machine's defaults, else at the nominal pace.
fn plan_timing(
    toolpaths: &dyn ToolpathProvider,
    doc: &WorkspaceDoc,
    plate: &SetupId,
    data: &ToolpathData,
    machine: Option<&(String, FirmwareConfiguration)>,
) -> PlanTiming {
    let machine = machine.map(|(model, configuration)| TimingMachine { model, configuration });
    toolpaths
        .timing(doc, plate, data, machine)
        .and_then(|timing| machine_timing(data, &timing))
        .unwrap_or_else(|| nominal_timing(data))
}

/// The diagnostics `found`, as the `Arc` already `held` while they are the same, so what is
/// made of them stays made.
fn unchanged_or(
    held: Option<&Arc<[ToolpathDiagnostic]>>,
    found: Vec<ToolpathDiagnostic>,
) -> Arc<[ToolpathDiagnostic]> {
    match held {
        Some(held) if held[..] == found[..] => Arc::clone(held),
        _ => Arc::from(found),
    }
}
