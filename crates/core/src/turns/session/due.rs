//! What has to happen to an agent at some moment, if nothing else does before.

use super::agent::Agent;
use crate::{
    App,
    checkpoints::Copying,
    errand::patience,
    error::Result,
    settings::settings,
    store::Document,
    turns::{
        ahead::GRACE,
        ends::{Again, End},
    },
};
use agents::{Failure, Out, Outcome, Protocol};
use api::{ThreadId, threads::Thread};
use std::time::Duration;
use tokio::time::Instant;

/// How often the clients see the output of a call that runs, which a person watches rather than reads.
const GLANCE: Duration = Duration::from_millis(100);
/// How long an agent has to end by itself, before it is told to.
pub const PATIENCE: Duration = Duration::from_secs(5);
/// How long it has from then on, before it is killed.
const DIES: Duration = Duration::from_secs(2);
/// How long it has to stop its turn. A person waits for it.
const STOPS: Duration = Duration::from_secs(4);
/// How long it has to go after that, with what it left running.
pub const GOES: Duration = Duration::from_secs(2);
/// How long an agent that alone knows its conversation is kept for the next prompt, in minutes.
const ONLY_COPY: u32 = 60;
/// How long it has to tell of what it left running, once that ended.
const LINGERS: Duration = Duration::from_secs(15);

#[derive(Clone, Copy)]
pub enum Due {
    Nothing,
    /// The agent may answer otherwise by now.
    Wake,
    /// The clients see how far its calls are.
    Show,
    /// It worked, nobody asked for more, and it has been kept ready long enough.
    Close,
    /// It never got ready for its turn.
    GiveUp,
    /// It did not do as it was told.
    Kill,
}

impl Agent {
    /// What has to happen later if nothing else does first.
    pub fn settle(&mut self) -> Result<()> {
        let now = Instant::now();
        if let Some(bytes) = self.run.unseen() {
            self.show_at.get_or_insert(now + pace(bytes));
        }
        if self.closed {
            return Ok(());
        }
        self.wake_at = self.codec.waits().map(|wait| {
            let kind = self.codec.wait_kind();
            match self.wake_at {
                Some((was, at)) if was == kind => (kind, at),
                _ => (kind, now + wait),
            }
        });
        // A prompt waits for its word, or has a turn already.
        let is_unsure = self.codec.is_fit().is_none();
        let step = if is_unsure || self.run.turn.is_some() { self.codec.unanswered() } else { None };
        if self.opening.as_ref().map(|(step, _)| step) != step.as_ref().map(|(step, _)| step) {
            self.opening = step.map(|(step, limit)| (step, now + patience(limit)));
        }
        if self.run.turn.is_some() {
            (self.close_at, self.lingers, self.has_worked) = (None, false, true);
            if self.run.interrupted {
                self.kill_at.get_or_insert(if self.codec.hears() { now + STOPS } else { now });
            }
        } else if self.run.protocol == Protocol::Acp && self.codec.is_spent() {
            // Nothing else ends what it left running.
            self.close();
        } else {
            self.kill_at = None;
            let is_shown = self.app.ahead.lock().shows(self.run.thread);
            self.is_ahead = self.is_ahead || is_shown;
            let is_left = !(self.run.background.is_empty() && self.run.jobs.is_empty()) || self.codec.may_wake();
            self.lingers = self.lingers || is_left;
            if is_shown || is_left || is_unsure {
                self.close_at = None;
            } else if self.codec.is_spent() {
                self.close_at = Some(now);
            } else if self.close_at.is_none() {
                let minutes = self.app.read(|view| {
                    let thread = view.get::<Thread>(self.run.thread)?;
                    if thread.session_generation != self.run.generation {
                        return Ok(0);
                    }
                    let private = thread.is_private();
                    let warm = settings(view)?.warm_process_minutes.0;
                    Ok(if private { warm.max(ONLY_COPY) } else { warm })
                })?;
                let is_kept = self.is_ahead || self.run.is_kept;
                let least =
                    [(is_kept, GRACE), (self.lingers, patience(LINGERS))].map(|(is_it, least)| is_it.then_some(least));
                let least = least.into_iter().flatten().max();
                let warm = Duration::from_secs(60 * u64::from(minutes));
                if warm.is_zero() && least.is_none() && self.has_worked {
                    // The next prompt is for another process, even one that comes right now.
                    self.close();
                    return Ok(());
                }
                self.close_at = Some(now + warm.max(least.unwrap_or_default()));
            }
        }
        Ok(())
    }

    pub fn next_due(&self) -> (Instant, Due) {
        let gives_up = self.opening.as_ref().map(|(_, at)| *at);
        let dues = [
            (self.show_at, Due::Show),
            (self.close_at, Due::Close),
            (gives_up, Due::GiveUp),
            (self.kill_at, Due::Kill),
            (self.wake_at.map(|(_, at)| at), Due::Wake),
        ];
        let first = dues.into_iter().filter_map(|(at, due)| Some((at?, due))).min_by_key(|(at, _)| *at);
        first.unwrap_or((Instant::now() + Duration::from_secs(3600), Due::Nothing))
    }

    pub fn act(&mut self, due: Due) -> Result<()> {
        match due {
            Due::Nothing => {}
            Due::Wake => {
                self.wake_at = None;
                self.wake()?;
            }
            Due::Show => {
                self.show_at = None;
                self.run.change(self.app, |run, tx| run.show(tx))?;
            }
            Due::Close => {
                // One that is freed after this look has not rung yet.
                let was_held = is_held(self.app, self.run.thread)?;
                // A prompt of this very moment still finds it ready.
                self.hand_over()?;
                if self.run.turn.is_none() {
                    if was_held || is_held(self.app, self.run.thread)? {
                        // Its bell rings once the prompt can go.
                        self.close_at = None;
                    } else {
                        self.close();
                    }
                }
            }
            Due::GiveUp => {
                let mut goes_on = false;
                self.commit(|_, codec, _| {
                    let mut out = Out::default();
                    goes_on = codec.late(&mut out);
                    Ok(out)
                })?;
                if !goes_on {
                    if self.run.turn.is_none() {
                        // What waited for its word has its turn with it, which says how it went.
                        self.give(true)?;
                    }
                    if let Some((step, limit)) = self.codec.unanswered()
                        && let Some(turn) = self.run.turn
                    {
                        let why = format!("{step} within {} s", limit.as_secs());
                        // Claude Code may hang on the conversation it goes on with: another one is told what was said.
                        let is_lost = self.run.protocol == Protocol::Claude && !self.codec.hears();
                        let how = if is_lost {
                            End::Said(Outcome::Failed { why: Failure::Lost, message: why })
                        } else {
                            End::Cut { why, again: Again::AfterError }
                        };
                        self.run.change(self.app, |run, tx| run.end(tx, turn, how))?;
                    }
                    self.close();
                    self.opening = None;
                    self.child.kill(DIES);
                }
            }
            Due::Kill => {
                self.kill_at = None;
                self.child.kill(DIES);
            }
        }
        Ok(())
    }
}

/// How long what runs can say more before it is shown again: a phone has 16 KB a second of it, whatever it prints.
fn pace(bytes: usize) -> Duration {
    GLANCE.max(Duration::from_millis(bytes as u64 / 16))
}

/// Whether a prompt is on its way to the agent, and waits for its folder or for a copy of its files: its own, or that of
/// a turn before it, which can be over first.
pub fn is_held(app: &'static App, thread: ThreadId) -> Result<bool> {
    let held = "SELECT 1 FROM commands WHERE thread = ?1 AND held IS NOT NULL LIMIT 1";
    app.read(|view| Ok(view.one::<i64>(held, [thread])?.is_some() || !Copying::of(view, thread)?.is_empty()))
}

#[cfg(test)]
mod tests {
    use super::{Duration, GLANCE, pace};

    #[test]
    fn a_command_that_prints_a_lot_is_shown_less_often() {
        assert_eq!((pace(0), pace(1500)), (GLANCE, GLANCE));
        assert_eq!(pace(32 << 10), Duration::from_secs(2) + Duration::from_millis(48));
    }
}
