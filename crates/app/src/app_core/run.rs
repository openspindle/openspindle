//! Sending a Run, Run's options and the finished job: Keep T, the setup's assists, Dismiss.

// The core's own types and imports (`Core`, `Event`, the ports and the state).
use super::*;
use crate::job::progress::program_line;
use crate::state::StartLine;
use openspindle_ports::machine::SimulatedBed;

impl Core {
    /// Sends a Run, for Run and for an interactive run alike: a simulator first takes `bed` (the
    /// plan's bed, which a real machine is never sent), then the machine `request`. The program
    /// is handed over under the stops lock, so a Stop, Disconnect, Connect or Reset sent since
    /// this call means it never starts, and one sent after finds the job and stops it. Its task,
    /// in flight until the program is sent, the bed step included.
    pub(super) fn send_run(&mut self, request: RunRequest, bed: Option<SimulatedBed>) -> TaskId {
        let simulator =
            self.state.machine.snapshot.connection.device.as_ref().is_some_and(|d| d.is_simulator());
        let bed = bed.filter(|_| simulator);
        let task = self.new_task("Run");
        self.state.machine.in_flight = Some((task, "Run"));
        let machine = self.services.machine.clone();
        let inbox = self.inbox.clone();
        let stops = self.tasks.stops.clone();
        let stops_then = *super::machine::lock(&stops);
        // One task: the bed, then the program only once the bed is set. Stop is its own task and
        // never waits behind this one.
        self.spawn_machine(task, async move {
            if let Some(bed) = bed
                && let Err(error) = machine.simulate_bed(bed).await
            {
                let result = Err(error);
                inbox.post(Event::Machine { task, op: MachineOp::SimulateBed, result }).await;
                return;
            }
            let sent = {
                let guard = super::machine::lock(&stops);
                (*guard == stops_then).then(|| machine.run(request))
            };
            let Some(sent) = sent else {
                let result = Err(MachineError::Cancelled);
                inbox.post(Event::Machine { task, op: MachineOp::RunStopped, result }).await;
                return;
            };
            let result = sent.await;
            inbox.post(Event::Machine { task, op: MachineOp::Run, result }).await;
        });
        task
    }

    /// Clears the finished job from the machine's snapshot (the availability says when there is
    /// one). It moves nothing.
    pub(super) fn dismiss_job(&mut self) {
        let machine = self.services.machine.clone();
        let inbox = self.inbox.clone();
        let task = self.new_task(DISMISS);
        self.spawn_machine(task, async move {
            let result = machine.dismiss_job().await;
            inbox.post(Event::Machine { task, op: MachineOp::Command(DISMISS), result }).await;
        });
    }

    /// Whether Run keeps the tool the machine holds; it applies only while that tool is the
    /// program's first ([`kept_tool`]).
    pub(super) fn keep_tool(&mut self, keep: bool) {
        self.state.job.keep_tool = keep;
        self.expire_approvals(false);
    }

    /// The line the next Run starts from, for the selected setup's program; the first line, or
    /// none, starts it from the top. The preview goes to that line. It moves nothing.
    pub(super) fn choose_start_line(&mut self, line: Option<u64>) {
        let program =
            self.state.selected_toolpath().and_then(|slot| slot.ready()).map(|data| data.program.clone());
        self.keep_start_line(line, program);
    }

    /// Clears the job that ended and chooses `line` of the program it ran, so that Run takes it up
    /// from there. It moves nothing: Run is still the user's.
    pub(super) fn resume_from(&mut self, line: u64) {
        let Some(job) = self.state.machine.snapshot.job.as_ref() else { return };
        if !job.phase.is_terminal() || !can_resume(&self.state, &job.id) {
            return;
        }
        self.choose_start_line(Some(line));
        self.dismiss_job();
    }

    fn keep_start_line(&mut self, line: Option<u64>, program: Option<Arc<str>>) {
        let start = line.filter(|line| *line > 1).zip(program);
        let setup = self.state.workspace.outline.selected.clone();
        self.state.job.start =
            start.zip(setup).map(|((line, program), setup)| StartLine { setup, line, program });
        self.expire_approvals(false);
        let command = PlaybackCmd::SeekLine(line.map_or(1, program_line));
        if self.availability(&Command::Playback(command)).allowed {
            self.playback(command);
        }
    }
}

/// Dismiss's task label, which the Job toolbar reads to show it pending.
pub(crate) const DISMISS: &str = "Dismiss";

/// The last run belongs to this project (New and Open clear last_run), this setup
/// and this exact program. Identical text from another setup is insufficient.
pub fn can_resume(state: &AppState, id: &str) -> bool {
    let Some(last) = state.job.last_run.as_ref().filter(|run| run.id == id) else { return false };
    let Some(session) = state.job.session.as_ref().filter(|session| session.id == id) else { return false };
    state.workspace.outline.selected.as_ref() == Some(&last.setup)
        && state
            .selected_toolpath()
            .and_then(|slot| slot.ready())
            .is_some_and(|data| same_program(&data.program, &session.data.program))
}

fn same_program(left: &Arc<str>, right: &Arc<str>) -> bool {
    Arc::ptr_eq(left, right) || left == right
}

/// The line of the selected program Run starts from when not the first: the one chosen, or while
/// its job is on the machine, the one the job started from.
pub fn start_line(state: &AppState) -> Option<u64> {
    let data = state.selected_toolpath()?.ready()?;
    if let Some(job) = &state.machine.snapshot.job {
        return state.job.session.as_ref()?.start_line.filter(|_| can_resume(state, &job.id));
    }
    let start = state.job.start.as_ref()?;
    (state.workspace.outline.selected.as_ref() == Some(&start.setup)
        && same_program(&start.program, &data.program))
    .then_some(start.line)
}

/// The tool Run would keep: the first tool change it plays, while no job is on the machine and
/// the connected machine holds that tool. None when nothing can be kept.
pub fn keepable_tool(state: &AppState) -> Option<i32> {
    let snapshot = &state.machine.snapshot;
    if snapshot.job.is_some() || !snapshot.is_connected() {
        return None;
    }
    let first = match start_line(state) {
        Some(_) => super::checklist::prepared_start(state)?.tool?,
        None => state.selected_toolpath()?.ready()?.first_tool_change?,
    };
    let held = snapshot.telemetry.as_ref()?.tool_number()?;
    (held == first).then_some(first)
}

/// What Run sends for the selected setup's program: its setup's assists, and whether it keeps
/// the tool the machine holds (only when the user asked and [`keepable_tool`] allows it).
pub(super) fn run_request(state: &AppState, id: String, name: String, data: &ToolpathData) -> RunRequest {
    let assists = state.workspace.outline.selected_setup().map(|plate| plate.assembly.assists);
    let keep = state.job.keep_tool && keepable_tool(state).is_some();
    let start_line = start_line(state);
    let contacts = data
        .operations
        .iter()
        .filter(|span| span.contacts && u64::from(span.last_line) >= start_line.unwrap_or(1))
        .map(|span| span.id.as_str().to_owned())
        .collect();
    RunRequest {
        id,
        name,
        source: data.program.to_string(),
        assists,
        keep_tool: keep.then_some(true),
        contacts,
        start_line,
    }
}
