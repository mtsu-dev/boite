//! What an agent is busy with, and since when.

use super::Run;
use crate::store::Tx;
use api::{
    ThreadId, Time, TurnId,
    threads::{Phase, Progress, ProgressChanged},
};

impl Run {
    /// It sums up its conversation.
    pub fn is_compacting(&self) -> bool {
        matches!(self.phase, Some((Phase::Compacting, ..)))
    }

    /// What its words and its tools say it is at, for few agents tell it themselves.
    pub(super) fn shows(&mut self, tx: &mut Tx, phase: Phase, detail: Option<String>) {
        if self.phase.as_ref().is_none_or(|(before, known, _)| (before, known) != (&phase, &detail)) {
            self.is_at(tx, phase, detail);
        }
    }

    pub(super) fn is_at(&mut self, tx: &mut Tx, phase: Phase, detail: Option<String>) {
        let since = self.phase.as_ref().filter(|(before, ..)| *before == phase).map_or(tx.now, |(.., since)| *since);
        self.phase = Some((phase, detail.clone(), since));
        if let Some(turn) = self.turn {
            progress(tx, self.thread, turn, phase, detail, since);
        }
    }
}

/// Says what the agent of a turn is busy with.
pub fn progress(tx: &mut Tx, thread_id: ThreadId, turn_id: TurnId, phase: Phase, detail: Option<String>, since: Time) {
    let progress = Progress { turn_id, phase, detail, at: tx.now, since };
    tx.emit(&ProgressChanged { thread_id, progress: progress.clone() });
    tx.live(move |live| live.edit(thread_id).progress = Some(progress));
}
