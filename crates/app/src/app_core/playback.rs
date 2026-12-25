//! The Job page's preview: playback of the selected setup's moves at their estimated times, and the
//! timeline following this window's job until the user scrubs away from it. Nothing here sends
//! anything to the machine.

// The core's own types and imports (`Core`, `Event`, the ports and the state).
use super::*;

impl Core {
    /// Resets playback when the selected setup or its plan changed.
    pub(super) fn refresh_playback(&mut self) {
        let plate = self.state.workspace.outline.selected.clone();
        let slot = plate.as_ref().and_then(|id| self.state.toolpaths.get(id));
        let key = slot.map(|slot| slot.key);
        if self.state.job.start.as_ref().is_some_and(|start| plate.as_ref() != Some(&start.setup)) {
            self.state.job.start = None;
        }
        let total = slot.and_then(|slot| slot.timing.as_ref()).map(|timing| timing.total_s);
        let playback = &mut self.state.job.playback;
        if playback.setup != plate || playback.key != key {
            playback.reset(plate, key);
            if let Some(total) = total {
                playback.set_total(total);
            }
        }
    }

    /// Moves playback on to now while it plays. True when it did.
    pub(super) fn advance_playback(&mut self) -> bool {
        if !self.state.job.playback.playing {
            return false;
        }
        let now = self.clock.now();
        self.state.job.playback.advance_to(now);
        self.update_frame();
        true
    }

    pub(super) fn update_frame(&mut self) {
        let playback: &mut JobPlayback = &mut self.state.job.playback;
        let slot = playback.setup.as_ref().and_then(|id| self.state.toolpaths.get(id));
        match slot {
            Some(ToolpathSlot { key, slot: Slot::Ready(data), timing: Some(timing), .. })
                if Some(*key) == playback.key =>
            {
                playback.update_frame(timing, data);
            }
            _ => playback.frame = None,
        }
    }

    pub(super) fn playback(&mut self, cmd: PlaybackCmd) {
        let availability = self.availability(&Command::Playback(cmd));
        if !availability.allowed {
            return self.refuse(availability);
        }
        let now = self.clock.now();
        let playable = playable(&self.state).ok();
        // Moving the preview while this window's job is followed scrubs away from it (view only).
        let moves_preview = !matches!(cmd, PlaybackCmd::Pause | PlaybackCmd::Speed(_));
        if moves_preview && let Some(job) = self.followed_job() {
            self.state.job.detached_from = Some(job);
        }
        let playback = &mut self.state.job.playback;
        match cmd {
            PlaybackCmd::Play => playback.play(now),
            PlaybackCmd::Pause => playback.pause(now),
            PlaybackCmd::Toggle if playback.playing => playback.pause(now),
            PlaybackCmd::Toggle => playback.play(now),
            PlaybackCmd::Seek(share) => {
                let share = if share.is_finite() { share.clamp(0.0, 1.0) } else { 0.0 };
                let total = playback.total_s;
                playback.seek(share * total, now);
            }
            PlaybackCmd::SeekMove(index) => {
                if let Some((_, timing)) = &playable {
                    playback.seek(timing.start_of(index), now);
                }
            }
            PlaybackCmd::SeekLine(line) => {
                if let Some((data, timing)) = &playable {
                    playback.pause(now);
                    playback.seek_line(line, timing, data, now);
                }
            }
            PlaybackCmd::Speed(speed) => playback.set_speed(speed, now),
        }
        self.update_frame();
    }

    /// The timeline follows this window's job again; the preview stops where it is.
    pub(super) fn back_to_live(&mut self) {
        self.state.job.detached_from = None;
        let now = self.clock.now();
        self.state.job.playback.pause(now);
        self.update_frame();
    }

    /// The listing keeps the line on show in view, or stops doing so.
    pub(super) fn follow(&mut self, follow: bool) {
        self.state.job.follow = follow;
    }

    /// The id of the job on the machine that this window's latest Run sent, once it reports
    /// progress: the job the timeline follows, while running and after it ended.
    fn followed_job(&self) -> Option<String> {
        let job = self.state.machine.snapshot.job.as_ref()?;
        let run = self.state.job.last_run.as_ref()?;
        (job.id == run.id && job.progress.is_some()).then(|| job.id.clone())
    }
}
