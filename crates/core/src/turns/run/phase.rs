//! What an agent is busy with, and since when.

use super::Run;
use crate::{store::Tx, words};
use api::{
    ThreadId, Time, TurnId,
    threads::{Phase, Progress, ProgressChanged},
};
use std::time::Duration;

/// How often the clients hear that an agent goes on with the same: they count how long nothing came.
const GOES_ON: Duration = Duration::from_secs(1);
/// How much of what an agent says of it is told, in letters.
const DETAIL: usize = 300;

impl Run {
    /// What the agent, its words or its tools say it is at.
    pub(super) fn is_at(&mut self, tx: &mut Tx, phase: Phase, detail: Option<String>) {
        let Some(turn) = self.turn else { return };
        let detail = detail.map(|detail| words::short(&detail, DETAIL)).filter(|detail| !detail.is_empty());
        let before = self.progress.as_ref().filter(|before| before.phase == phase);
        if before.is_some_and(|before| before.detail == detail && tx.now - before.provider_at < GOES_ON) {
            return;
        }
        let since = before.map_or(tx.now, |before| before.since);
        self.progress = Some(progress(tx, self.thread, turn, phase, detail, since));
    }

    /// It does more of what it is at.
    pub(super) fn goes_on(&mut self, tx: &mut Tx) {
        if let Some(Progress { phase, detail, .. }) = self.progress.clone() {
            self.is_at(tx, phase, detail);
        }
    }

    /// Tells the clients again what only the last core told them.
    pub(super) fn show_phase(&self, tx: &mut Tx) {
        if let Some(progress) = &self.progress {
            tell(tx, self.thread, progress.clone());
        }
    }

    /// Its provider answers, though nothing of it shows.
    pub(super) fn is_heard(&mut self, tx: &mut Tx) {
        if let Some(progress) = self.progress.as_mut().filter(|before| tx.now - before.provider_at >= GOES_ON) {
            progress.provider_at = tx.now;
            tell(tx, self.thread, progress.clone());
        }
    }
}

/// Says what the agent of a turn is busy with.
pub fn progress(
    tx: &mut Tx,
    thread_id: ThreadId,
    turn_id: TurnId,
    phase: Phase,
    detail: Option<String>,
    since: Time,
) -> Progress {
    let progress = Progress { turn_id, phase, detail, at: tx.now, since, provider_at: tx.now };
    tell(tx, thread_id, progress.clone());
    progress
}

fn tell(tx: &mut Tx, thread_id: ThreadId, progress: Progress) {
    tx.emit(&ProgressChanged { thread_id, progress: progress.clone() });
    tx.live(move |live| live.edit(thread_id).progress = Some(progress));
}
