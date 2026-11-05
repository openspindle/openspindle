//! The machine's height map: Retrieve reads it (a read only: nothing moves), and the map read is
//! kept in the project (`heightMap.store`) as a noted change, not an undo step. Clear is the
//! machine command `ClearHeightMap`, gated like every other.

// The core's own types and imports (`Core`, `Event`, the ports and the state).
use super::*;
use openspindle_ports::HeightMap;

impl Core {
    pub(super) fn height_map(&mut self) {
        let task = self.new_task("Retrieve height map");
        self.state.height_map.reading = Some(task);
        self.state.height_map.error = None;
        let machine = self.services.machine.clone();
        let post = self.project_post();
        self.spawn(async move {
            // A read that panics still ends, so Retrieve never stays busy.
            let result = match tokio::spawn(async move { machine.read_height_map().await }).await {
                Ok(result) => result,
                Err(error) => {
                    log::error!("the height map read stopped: {error}");
                    Err(MachineError::Transport("The height map read stopped unexpectedly.".into()))
                }
            };
            post.post(ProjectDone::HeightMapRead { task, result }).await;
        });
    }

    /// A read came back: the map goes into the project, a failure stays for the dialog and the
    /// review to show. A read for a project since replaced is dropped (session.rs).
    pub(super) fn height_map_read(&mut self, task: TaskId, result: Result<HeightMap, MachineError>) {
        if self.state.height_map.reading == Some(task) {
            self.state.height_map.reading = None;
        }
        match result {
            Ok(map) => {
                self.finish_task(task, TaskStatus::Succeeded);
                self.state.height_map.error = None;
                self.state.height_map.read_at = Some(unix_ms());
                self.edit(Edit::HeightMapStore { map });
            }
            Err(error) => {
                self.finish_task(task, machine_status(&error));
                self.state.height_map.error = Some(read_error(&error));
            }
        }
    }
}

/// What a failed read says, as a sentence.
fn read_error(error: &MachineError) -> String {
    match error {
        MachineError::Cancelled => "The read was cancelled.".to_owned(),
        MachineError::NotConnected => "No machine connected.".to_owned(),
        error => {
            let text = error.to_string();
            let mut chars = text.chars();
            let sentence = match chars.next() {
                Some(first) => first.to_uppercase().chain(chars).collect::<String>(),
                None => "Could not retrieve the height map".to_owned(),
            };
            match sentence.ends_with('.') {
                true => sentence,
                false => format!("{sentence}."),
            }
        }
    }
}
