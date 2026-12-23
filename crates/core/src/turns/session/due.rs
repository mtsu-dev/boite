//! What has to happen to an agent at some moment, if nothing else does before.

use super::agent::Agent;
use crate::{App, background, error::Result, settings::settings, turns::ahead::GRACE};
use api::{ThreadId, threads::Thread};
use std::time::Duration;
use tokio::time::Instant;

/// How often the clients see the output of a call that runs, which a person watches rather than reads.
const GLANCE: Duration = Duration::from_millis(100);
/// How long an agent has to end by itself, before it is killed.
pub const PATIENCE: Duration = Duration::from_secs(10);
/// How long it has to stop its turn. A person waits for it.
const STOPS: Duration = Duration::from_secs(4);
/// How long an agent that alone knows its conversation is kept for the next prompt, in minutes.
const ONLY_COPY: u32 = 60;
/// How long it has to say that it began. It waits a third of that for a server of tools that never answers.
pub const BEGINS: Duration = Duration::from_secs(90);
/// How long it has to tell of what it left running, once that ended.
const LINGERS: Duration = background::GRACE;

#[derive(Clone, Copy)]
pub enum Due {
    Nothing,
    /// The agent may answer otherwise by now.
    Wake,
    /// The clients see how far its calls are.
    Show,
    /// It worked, nobody asked for more, and it has been kept ready long enough.
    Close,
    /// It never began.
    GiveUp,
    /// It did not do as it was told.
    Kill,
}

impl Agent {
    /// What has to happen later if nothing else does first.
    pub fn settle(&mut self) -> Result<()> {
        let now = Instant::now();
        if self.run.has_unseen() {
            self.show_at.get_or_insert(now + GLANCE);
        }
        if self.closed {
            return Ok(());
        }
        self.wake_at = self.codec.waits().map(|wait| self.wake_at.unwrap_or(now + wait));
        // One that sums up its conversation first has begun, however long that takes.
        let begins = self.run.turn.is_some() && !self.codec.hears() && !self.run.is_compacting();
        self.late_at = begins.then(|| self.late_at.unwrap_or(now + BEGINS));
        if self.run.turn.is_some() {
            (self.close_at, self.lingers) = (None, false);
            if self.run.interrupted {
                self.kill_at.get_or_insert(if self.codec.hears() { now + STOPS } else { now });
            }
        } else if self.codec.is_worn() {
            self.close();
        } else {
            self.kill_at = None;
            let is_shown = self.app.ahead.lock().shows(self.run.thread);
            self.is_ahead = self.is_ahead || is_shown;
            let is_left = !self.run.background.is_empty() || !self.run.jobs.is_empty();
            self.lingers = self.lingers || is_left;
            if is_shown || is_left {
                self.close_at = None;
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
                let least = [(is_kept, GRACE), (self.lingers, LINGERS)].map(|(is_it, least)| is_it.then_some(least));
                let least = least.into_iter().flatten().max();
                let warm = Duration::from_secs(60 * u64::from(minutes));
                if warm.is_zero() && least.is_none() && !self.is_new {
                    self.close();
                    return Ok(());
                }
                self.close_at = Some(now + warm.max(least.unwrap_or_default()));
            }
        }
        Ok(())
    }

    pub fn next_due(&self) -> (Instant, Due) {
        let dues = [
            (self.show_at, Due::Show),
            (self.close_at, Due::Close),
            (self.late_at, Due::GiveUp),
            (self.kill_at, Due::Kill),
            (self.wake_at, Due::Wake),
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
                self.app.write(|tx| self.run.show(tx))?;
            }
            Due::Close => {
                // A prompt of this very moment still finds it ready.
                self.hand_over()?;
                if self.run.turn.is_none() {
                    if is_held(self.app, self.run.thread)? {
                        // Its bell rings once the prompt can go.
                        self.close_at = None;
                    } else {
                        self.close();
                    }
                }
            }
            Due::GiveUp => {
                (self.late_at, self.is_late) = (None, true);
                self.closed = true;
                self.child.kill(Duration::ZERO);
            }
            Due::Kill => {
                self.kill_at = None;
                self.child.kill(PATIENCE / 5);
            }
        }
        Ok(())
    }
}

/// Whether a prompt is on its way to the agent, and waits for its folder or for the copy of its files.
fn is_held(app: &'static App, thread: ThreadId) -> Result<bool> {
    let held = "SELECT 1 FROM commands WHERE thread = ?1 AND held IS NOT NULL LIMIT 1";
    app.read(|view| Ok(view.one::<i64>(held, [thread])?.is_some()))
}
