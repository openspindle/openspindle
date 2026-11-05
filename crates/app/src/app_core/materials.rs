//! The Materials library kept on this computer: read at start, changed by the Material editor
//! (`MaterialCmd::Put`, `Remove`), each change an undo step, and saved with each
//! change. Nothing stored is the starter library.

use std::sync::Arc;

use openspindle_ports::composition::Material;
use openspindle_ports::host::{Loaded, MaterialLibrary};
use openspindle_ports::{HostError, LibraryReason};

// The core's own types and imports (`Core`, `Event`, the ports and the state).
use super::*;

impl Core {
    /// Reads the stored Materials library.
    pub(super) fn load_materials(&mut self) {
        let storage = self.services.storage.clone();
        let inbox = self.inbox.clone();
        self.spawn(async move {
            let result = storage.load_materials().await;
            inbox.post(Event::Done(Box::new(move |core: &mut Core| core.materials_loaded(result)))).await;
        });
    }

    /// The stored library, or the starter library where it is not stored or does not hold
    /// together (said in a notice, and not written over until it changes).
    fn materials_loaded(&mut self, result: Result<Loaded<MaterialLibrary>, HostError>) {
        let library = match result {
            Ok(Loaded { data, issues }) => {
                self.state.libraries.issues.extend(issues);
                match data.validate() {
                    Ok(()) => data,
                    Err(invalid) => {
                        self.notice(
                            NoticeLevel::Warning,
                            LibraryReason::MaterialsUnread { error: invalid.0.clone() },
                        );
                        MaterialLibrary::default()
                    }
                }
            }
            Err(HostError::NotAvailable(reason)) => {
                log::info!("the Materials library is not stored: {reason}");
                MaterialLibrary::default()
            }
            Err(error) => {
                self.notice(
                    NoticeLevel::Warning,
                    LibraryReason::MaterialsUnread { error: error.to_string() },
                );
                MaterialLibrary::default()
            }
        };
        self.state.libraries.materials = Some(Arc::new(library));
        self.bump();
    }

    /// Keeps `material` in the library, in place of its material of that id or as a new one.
    pub(super) fn put_material(&mut self, material: Material) {
        let mut library = self.materials_library();
        match library.materials.iter_mut().find(|held| held.id == material.id) {
            Some(held) => *held = material,
            None => library.materials.push(material),
        }
        self.record_materials("Change Material", library.clone());
        self.keep_materials(library);
    }

    /// Takes material `id` out of the library. Models drawn in it are drawn in their meshes' own
    /// colours until it is chosen again.
    pub(super) fn remove_material(&mut self, id: &str) {
        let mut library = self.materials_library();
        library.materials.retain(|material| material.id != id);
        if let Some(Dialog::ConfirmRemoveMaterial { model, .. }) = &self.state.shell.dialog {
            let model = model.clone();
            self.state.shell.dialog = Some(Dialog::Materials { model, material: None });
        }
        self.record_materials("Remove Material", library.clone());
        self.keep_materials(library);
    }

    /// The library as it is now: the starter library before it is read.
    fn materials_library(&self) -> MaterialLibrary {
        self.state.libraries.materials.as_deref().cloned().unwrap_or_default()
    }

    /// The Materials library changed to `library`: one undo step, which keeps it as it was again.
    fn record_materials(&mut self, label: &str, library: MaterialLibrary) {
        if library.validate().is_err() {
            return;
        }
        let mut before = self.state.workspace.libraries.as_ref().clone();
        before.materials = Some(Arc::new(self.materials_library()));
        let after = UndoLibraries { materials: Some(Arc::new(library)), ..before.clone() };
        self.record_libraries(label, None, before, after);
    }

    /// `library` in place of the library, and saved; refused where it does not hold together.
    pub(super) fn keep_materials(&mut self, library: MaterialLibrary) {
        if let Err(invalid) = library.validate() {
            return self.refuse_with(&invalid.0);
        }
        self.state.libraries.materials = Some(Arc::new(library.clone()));
        self.bump();
        let storage = self.services.storage.clone();
        let inbox = self.inbox.clone();
        let task = self.spawn(async move {
            match storage.save_materials(library).await {
                Ok(()) => {}
                Err(HostError::NotAvailable(reason)) => {
                    log::info!("the Materials library is not stored: {reason}")
                }
                Err(error) => {
                    let message = LibraryReason::MaterialsUnsaved { error: error.to_string() };
                    let done = Box::new(move |core: &mut Core| core.notice(NoticeLevel::Warning, message));
                    inbox.post(Event::Done(done)).await;
                }
            }
        });
        self.io_tasks.push(task);
    }
}
