//! What an agent is busy with, since when, and when it was last heard.

use super::Run;
use crate::{error::Result, store::Tx, words};
use api::{
    ThreadId, Time, TurnId,
    threads::{Phase, Progress, ProgressChanged},
    turns::Turn,
};

/// How often the clients hear that it goes on with the same, in milliseconds.
const PACE: i64 = 1000;
/// How much is shown of what it says of itself, in letters.
const DETAIL: usize = 300;

impl Run {
    /// What it is at. Few agents tell it themselves: for the others their words and their tools do.
    pub(super) fn is_at(&mut self, tx: &mut Tx, phase: Phase, detail: Option<&str>) {
        let Some(turn_id) = self.turn else { return };
        let detail =
            detail.map(|detail| words::start(&words::line(detail), DETAIL)).filter(|detail| !detail.is_empty());
        let before = self.progress.as_ref().filter(|before| before.phase == phase);
        let is_new = before.is_none_or(|before| before.detail != detail);
        let since = before.map_or(tx.now, |before| before.since);
        self.shows(tx, Progress { turn_id, phase, detail, at: tx.now, since, provider_at: Some(tx.now) }, is_new);
    }

    /// A sign of life from its provider, which says nothing of what it is at.
    pub fn is_heard(&mut self, tx: &mut Tx) -> Result<()> {
        let Some(turn_id) = self.turn else { return Ok(()) };
        let before = match self.progress.take() {
            Some(before) => before,
            None => {
                let at = tx.get::<Turn>(turn_id)?.started_at.unwrap_or(tx.now);
                Progress { turn_id, phase: Phase::Starting, detail: None, at, since: at, provider_at: None }
            }
        };
        self.shows(tx, Progress { provider_at: Some(tx.now), ..before }, false);
        Ok(())
    }

    /// Tells the clients again what only the last core told them.
    pub(super) fn show_phase(&mut self, tx: &mut Tx) {
        if let Some(progress) = self.progress.clone() {
            self.shows(tx, progress, true);
        }
    }

    /// Who asks sees it at once. The others hear it when it is new, or now and then.
    fn shows(&mut self, tx: &mut Tx, progress: Progress, is_new: bool) {
        self.progress = Some(progress.clone());
        let thread_id = self.thread;
        if is_new || tx.now.0 - self.told_at.0 >= PACE {
            self.told_at = tx.now;
            tx.emit(&ProgressChanged { thread_id, progress: progress.clone() });
        }
        tx.live(move |live| live.edit(thread_id).progress = Some(progress));
    }
}

/// Says what a turn is at while no agent of it runs.
pub fn progress(tx: &mut Tx, thread_id: ThreadId, turn_id: TurnId, phase: Phase, detail: Option<String>, since: Time) {
    let progress = Progress { turn_id, phase, detail, at: tx.now, since, provider_at: None };
    tx.emit(&ProgressChanged { thread_id, progress: progress.clone() });
    tx.live(move |live| live.edit(thread_id).progress = Some(progress));
}
