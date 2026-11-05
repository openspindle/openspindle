//! The shell and the views: pages, dialogs, panels, theme, help, notices, cameras and hiding.

// The core's own types and imports (`Core`, `Event`, the ports and the state).
use super::*;
use openspindle_ports::ProjectReason;
use openspindle_scene::{Insets, OrbitCamera, Projection};

impl Core {
    pub(super) fn shell(&mut self, cmd: ShellCmd) {
        let shell = &mut self.state.shell;
        match cmd {
            ShellCmd::SetPage(page) => self.show_page(page),
            ShellCmd::OpenDocument(subject) => {
                if let DocumentSubject::Model(model) = &subject
                    && !self.state.model_library.list.iter().flatten().any(|listed| listed.id == *model)
                {
                    return self.refuse_with(ProjectReason::LibraryModelGone);
                }
                let id = self.open_document(subject);
                self.show_page(Page::Document(id));
            }
            ShellCmd::CloseDocument(id) => {
                let Some(document) = shell.document(id) else { return };
                match document.subject.clone() {
                    DocumentSubject::Project => self.unless_unsaved(Pending::CloseProject),
                    subject @ DocumentSubject::Model(_) => self.close_document(subject),
                }
            }
            ShellCmd::Design { document, cmd } => {
                let Some(open) = shell.documents.iter_mut().find(|held| held.id == document) else { return };
                let design = &mut open.design;
                match cmd {
                    DesignCmd::Select(item) => {
                        design.picking &= design.selection == item;
                        // Moving goes on from one part to another, and ends on anything else.
                        design.moving &=
                            matches!(&item, Some(crate::DesignItem::Model(path)) if !path.is_root());
                        design.selection = item;
                    }
                    DesignCmd::Search(text) => design.search = text,
                    // A point is picked, the one selected.
                    DesignCmd::Pick(on) => {
                        design.picking =
                            on && matches!(design.selection, Some(crate::DesignItem::Point { .. }));
                        design.moving &= !design.picking;
                    }
                    // A part below the root is moved, the one selected.
                    DesignCmd::Move(on) => {
                        design.moving = on
                            && matches!(&design.selection, Some(crate::DesignItem::Model(path)) if !path.is_root());
                        design.picking &= !design.moving;
                    }
                }
            }
            ShellCmd::OpenDialog(dialog) => {
                let opened = dialog.clone();
                shell.dialog = Some(dialog);
                match opened {
                    // The library as it is now, listed each time the dialog opens; for a setup,
                    // its fixtures.
                    Dialog::Models(plate) => {
                        if plate.is_some() {
                            self.state.model_library.filter =
                                Some(openspindle_ports::composition::Category::Fixture);
                        }
                        self.list_models()
                    }
                    // Each opening starts from the machine's work offset.
                    Dialog::SetWorkOffset => self.state.device.origin_at = None,
                    // Each opening starts from the project's settings.
                    Dialog::WorkspaceSettings => self.state.shell.rule_severities.clear(),
                    // The apps and their installs, looked for again each time the dialog opens.
                    Dialog::Agents => self.refresh_agents(),
                    // The add-in in Fusion's add-ins folder, looked for again each time it opens.
                    Dialog::Fusion => self.look_for_fusion_add_in(),
                    // A search on opening, as the picker's query on mount; never retried.
                    Dialog::Connect
                        if !self.state.machine.discovering
                            && availability(&self.state, &Command::Machine(MachineCmd::Discover)).allowed =>
                    {
                        self.discover()
                    }
                    _ => {}
                }
            }
            ShellCmd::CloseDialog => shell.dialog = None,
            ShellCmd::RuleSeverity { rule, severity } => {
                match shell.rule_severities.iter_mut().find(|(chosen, _)| *chosen == rule) {
                    Some(chosen) => chosen.1 = severity,
                    None => shell.rule_severities.push((rule, severity)),
                }
            }
            ShellCmd::ResetRuleSeverities => shell.rule_severities.clear(),
            ShellCmd::SetPanelWidth { panel, width } => {
                if !width.is_finite() {
                    return;
                }
                let range = panel.range();
                let width = width.clamp(*range.start(), *range.end());
                let widths = &mut shell.panel_widths;
                let slot = match panel {
                    PanelId::PrepareSidebar => &mut widths.prepare_sidebar,
                    PanelId::JobDetails => &mut widths.job_details,
                    PanelId::JobProgram => &mut widths.job_program,
                };
                if *slot != width {
                    *slot = width;
                    self.prefs_changed(PrefField::Panel(panel));
                }
            }
            ShellCmd::SetTheme(theme) => {
                if shell.theme != theme {
                    shell.theme = theme;
                    self.prefs_changed(PrefField::Theme);
                }
            }
            ShellCmd::SystemTheme(dark) => shell.system_dark = dark,
            ShellCmd::DismissNotice(id) => self.state.notices.retain(|notice| notice.id != id),
            // Answered in `execute`, for the user only.
            ShellCmd::Approve(_) | ShellCmd::Deny(_) => {}
            ShellCmd::SetAllowAgents(on) => self.set_allow_agents(on),
            ShellCmd::InstallAgent(app) => self.install_agent(app),
            ShellCmd::InstallFusionAddIn => self.install_fusion_add_in(),
            ShellCmd::SetDiagnostics(patch) => self.set_diagnostics(patch),
            ShellCmd::OpenNotificationSettings => self.open_notification_settings(),
            ShellCmd::ConfirmQuit => {
                if matches!(shell.dialog, Some(Dialog::ConfirmQuitWhileRunning)) {
                    shell.dialog = None;
                    shell.close_approved = true;
                }
            }
            ShellCmd::RequestClose => {
                if !self.state.shell.close_approved {
                    self.unless_unsaved(Pending::Close);
                }
            }
            ShellCmd::Unsaved(choice) => {
                let Some(Dialog::UnsavedChanges(pending)) = self.state.shell.dialog.clone() else {
                    return;
                };
                let allowed = availability(&self.state, &Command::Shell(ShellCmd::Unsaved(choice.clone())));
                if !allowed.allowed {
                    return self.refuse(allowed);
                }
                match choice {
                    UnsavedChoice::Cancel => self.state.shell.dialog = None,
                    UnsavedChoice::Discard => {
                        self.state.shell.dialog = None;
                        self.go_on(pending);
                    }
                    UnsavedChoice::Save(path) => {
                        if self.state.work.is(&Work::SaveProject) {
                            return self.refuse_with(ProjectReason::Saving);
                        }
                        if self.state.workspace.file_dialog {
                            return self.refuse_with(ProjectReason::FileDialogOpen);
                        }
                        let Some(path) = path.or_else(|| self.state.workspace.file.clone()) else {
                            self.state.shell.dialog = None;
                            self.ask_file(FilePurpose::SaveAs { then: Some(pending) });
                            return;
                        };
                        self.state.shell.dialog = None;
                        self.start_save(path, Some(pending), None);
                    }
                }
            }
        }
    }

    /// Shows `page` in front.
    pub(super) fn show_page(&mut self, page: Page) {
        if self.state.shell.page == page {
            return;
        }
        self.state.shell.page = page;
        self.state.view.hover = None;
        // Home lists the Fusion documents as they are now.
        if page == Page::Home {
            self.list_fusion_documents();
        }
    }

    /// The open document of `subject`, opened (in its mode, with a viewer of its own) when it
    /// is not open.
    pub(super) fn open_document(&mut self, subject: DocumentSubject) -> DocumentId {
        if let Some(document) = self.state.shell.document_of(&subject) {
            return document.id;
        }
        let shell = &mut self.state.shell;
        let id = DocumentId(shell.next_document);
        shell.next_document += 1;
        let mode = match subject {
            DocumentSubject::Project => Mode::Manufacture,
            DocumentSubject::Model(_) => Mode::Design,
        };
        shell.documents.push(Document { id, subject, mode, design: DesignView::default() });
        let view = &mut self.state.view;
        view.viewports.insert(ViewportId::Document(id), ViewportState::projecting(view.projection));
        id
    }

    /// Closes the document of `subject`, with its viewer; Home shows when it was in front.
    pub(super) fn close_document(&mut self, subject: DocumentSubject) {
        let Some(id) = self.state.shell.document_of(&subject).map(|document| document.id) else { return };
        self.state.shell.documents.retain(|document| document.id != id);
        let viewport = ViewportId::Document(id);
        self.state.view.viewports.remove(&viewport);
        if self.state.view.hover.is_some_and(|(at, _)| at == viewport) {
            self.state.view.hover = None;
        }
        if self.state.shell.page == Page::Document(id) {
            self.show_page(Page::Home);
        }
    }

    pub(super) fn view(&mut self, cmd: ViewCmd) {
        let view = &mut self.state.view;
        match cmd {
            ViewCmd::Camera { viewport, camera } => {
                let finite = camera.target.is_finite()
                    && camera.yaw.is_finite()
                    && camera.pitch.is_finite()
                    && camera.distance.is_finite()
                    && camera.zoom.is_finite();
                if finite {
                    // The setting decides how every view projects.
                    let camera = OrbitCamera { projection: view.projection, ..camera };
                    if let Some(state) = view.viewports.get_mut(&viewport) {
                        state.camera = camera;
                    }
                }
            }
            ViewCmd::Resized { viewport, size } => {
                if !(size[0].is_finite() && size[1].is_finite() && size[0] > 0.0 && size[1] > 0.0) {
                    return;
                }
                let Some(state) = view.viewports.get_mut(&viewport) else { return };
                state.size = Some(size);
                if let Some((bounds, covered)) = state.pending_bounds.take() {
                    fit(state, bounds, size, covered);
                }
            }
            ViewCmd::Preset { viewport, preset } => {
                let Some(state) = view.viewports.get_mut(&viewport) else { return };
                state.camera.set_preset(preset);
                // The viewport answers with its scene's bounds, as for any pending fit.
                state.fit_pending = true;
                state.pending_bounds = None;
            }
            ViewCmd::Fit { viewport, bounds: None, .. } => {
                if let Some(state) = view.viewports.get_mut(&viewport) {
                    state.fit_pending = true;
                }
            }
            ViewCmd::Fit { viewport, bounds: Some(bounds), covered } => {
                if !bounds.is_valid() || !covered.is_valid() {
                    return;
                }
                let Some(state) = view.viewports.get_mut(&viewport) else { return };
                state.fit_pending = false;
                match state.size {
                    Some(size) => fit(state, bounds, size, covered),
                    None => state.pending_bounds = Some((bounds, covered)),
                }
            }
            ViewCmd::Zoom { viewport, step } => {
                let Some(state) = view.viewports.get_mut(&viewport) else { return };
                let height = state.size.map_or(1.0, |size| size[1]);
                let factor = ZOOM_STEP.powi(step.clamp(-20, 20));
                state.camera.zoom_by(factor, Vec2::ZERO, height);
            }
            ViewCmd::ShowRapids(show) => {
                if view.show_rapids != show {
                    view.show_rapids = show;
                    self.prefs_changed(PrefField::ShowRapids);
                }
            }
            ViewCmd::ShowGrid(show) => {
                let grid = Some(if show { Visibility::Show } else { Visibility::Hide });
                if view.visibility.grid != grid {
                    view.visibility.grid = grid;
                }
            }
            ViewCmd::Visibility(visibility) => {
                if view.visibility != visibility {
                    view.visibility = visibility;
                }
            }
            ViewCmd::VisualStyle(style) => {
                if view.style != style {
                    view.style = style;
                    self.prefs_changed(PrefField::VisualStyle);
                }
            }
            ViewCmd::Projection(projection) => {
                if view.projection != projection {
                    set_projection(view, projection);
                    self.prefs_changed(PrefField::Projection);
                }
            }
            ViewCmd::SelectionFilter(filter) => view.selection_filter = filter,
            ViewCmd::Hover { viewport, target } => {
                let next = target.map(|target| (viewport, target));
                let other_viewport = view.hover.is_some_and(|(id, _)| id != viewport);
                if (next.is_none() && other_viewport) || !view.viewports.contains_key(&viewport) {
                    return;
                }
                if view.hover != next {
                    view.hover = next;
                }
            }
            ViewCmd::Highlight(target) => {
                if view.highlight != target {
                    view.highlight = target;
                }
            }
            ViewCmd::SetHidden { item, hidden } => {
                if hidden {
                    view.hidden.insert(item);
                } else {
                    view.hidden.remove(&item);
                }
            }
        }
    }
}

/// Sets how the views project, every viewport's camera with it.
pub(super) fn set_projection(view: &mut ViewState, projection: Projection) {
    view.projection = projection;
    for state in view.viewports.values_mut() {
        state.camera.projection = projection;
    }
}

/// Frames `bounds` in what `covered` leaves free of a viewport `size` points large.
pub(super) fn fit(state: &mut ViewportState, bounds: FitBox, size: [f32; 2], covered: Insets) {
    let (min, max) = (Vec3::from_array(bounds.min), Vec3::from_array(bounds.max));
    state.camera.fit_within(min, max, Vec2::from_array(size), covered);
    state.fit_pending = false;
    state.pending_bounds = None;
}
