//! OpenSpindle's add-in in Autodesk Fusion's add-ins folder: looked for when the Fusion dialog
//! opens, and installed (or updated) when the user asks, once. Nothing here talks to Fusion or
//! moves the machine.

// The core's own types and imports (`Core`, `Event`, the ports and the state).
use super::*;
use openspindle_ports::HostError;
use openspindle_ports::host::FusionAddIn;

impl Core {
    /// Looks again at the add-in in Fusion's add-ins folder.
    pub(super) fn look_for_fusion_add_in(&mut self) {
        let add_in = self.services.fusion_add_in.clone();
        let inbox = self.inbox.clone();
        self.spawn(async move {
            let found = add_in.look().await;
            inbox.post(Event::Done(Box::new(move |core| core.state.fusion.add_in = Some(found)))).await;
        });
    }

    /// Copies the app's add-in into Fusion's add-ins folder, as the Fusion dialog's row says.
    pub(super) fn install_fusion_add_in(&mut self) {
        let add_in = self.services.fusion_add_in.clone();
        let inbox = self.inbox.clone();
        let task = self.new_task("Install Add-In in Autodesk Fusion");
        self.spawn(async move {
            let result = add_in.install().await;
            let found = add_in.look().await;
            let done = move |core: &mut Core| core.fusion_add_in_installed(task, result, found);
            inbox.post(Event::Done(Box::new(done))).await;
        });
    }

    /// Installing ended with `result`, the add-in then as `found`.
    fn fusion_add_in_installed(&mut self, task: TaskId, result: Result<(), HostError>, found: FusionAddIn) {
        self.state.fusion.add_in = Some(found);
        match result {
            Ok(()) => {
                self.finish_task(task, TaskStatus::Succeeded);
                self.state.fusion.add_in_installed = true;
            }
            Err(error) => {
                self.finish_task(task, TaskStatus::Failed(error.to_string().into()));
                self.notice(
                    NoticeLevel::Error,
                    format!("Could not install the add-in in Autodesk Fusion: {error}"),
                );
            }
        }
    }
}
