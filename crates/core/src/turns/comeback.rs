//! Which conversations go on by themselves once Boite is back, and one after the other.
//!
//! The person says for how long an absence still counts as an interruption (`resumeAfterAbsence`). After a longer one,
//! what a conversation was about may be long settled, and it waits for them.

use super::{Again, resume::give_up, session::lost};
use crate::{
    App,
    error::Result,
    import,
    settings::settings,
    store::{Db, Tx},
    team,
};
use api::{
    ThreadId, Time,
    settings::Absence,
    threads::Thread,
    turns::{Operation, RetryKind, Turn},
};
use std::{collections::HashSet, time::Duration};
use tokio::{
    select,
    sync::Notify,
    time::{Instant, sleep_until},
};

/// How long the agent of one that comes back waits after the one before it: fifty that start in the same second take the
/// machine and the plan of an account all at once.
const GAP: Duration = Duration::from_secs(1);

/// What was last seen after this goes on by itself.
pub fn since(db: &Db, now: Time) -> Result<Time> {
    Ok(limit(settings(db)?.resume_after_absence, now))
}

fn limit(longest: Absence, now: Time) -> Time {
    let hours = match longest {
        Absence::Never => 0,
        Absence::Hour => 1,
        Absence::SixHours => 6,
        Absence::Day => 24,
        Absence::Week => 7 * 24,
        Absence::Always => return Time(0),
    };
    now - Duration::from_secs(hours * 60 * 60)
}

/// The conversations that had something to do when the last core ended, whose agent did not outlive it.
#[derive(Default)]
pub struct Returning {
    threads: HashSet<ThreadId>,
    /// When the next one may start.
    next: Option<Instant>,
}

impl Returning {
    pub fn expect(&mut self, threads: impl IntoIterator<Item = ThreadId>) {
        self.threads.extend(threads);
    }

    /// When the agent of a conversation starts, if it is one of them.
    fn place(&mut self, thread: ThreadId, now: Instant) -> Option<Instant> {
        if !self.threads.remove(&thread) {
            return None;
        }
        let at = self.next.map_or(now, |next| next.max(now));
        self.next = Some(at + GAP);
        Some(at)
    }
}

/// Those with something to do at the start of a core.
const BUSY: &str = "SELECT id FROM runs UNION SELECT thread FROM commands
    UNION SELECT thread FROM turns INDEXED BY turns_active WHERE status = 'queued' OR status = 'running'
    UNION SELECT id FROM threads INDEXED BY threads_unsettled WHERE instr(data ->> 'activityControls', '\"active\"')";

/// Has them come back one after the other.
pub fn expect(app: &'static App) -> Result<()> {
    let busy: Vec<ThreadId> = app.read(|view| view.all(BUSY, [], |row| row.get(0)))?;
    app.returning.lock().expect(busy);
    Ok(())
}

/// Lets those before it start first. One that a person has on a screen waits for nobody.
pub async fn take_place(app: &'static App, thread: ThreadId, bell: &Notify) {
    let Some(at) = app.returning.lock().place(thread, Instant::now()) else { return };
    while app.ending.borrow().is_none() && !app.ahead.lock().shows(thread) {
        select! {
            () = sleep_until(at) => return,
            () = bell.notified() => {}
        }
    }
}

/// What was to go on by itself and had no agent yet as the last core ended: a turn that waited for its [place](take_place),
/// and one planned after an error. It waits for a person if somebody `closed` that core, or if it was before `old`.
pub fn leave_be(tx: &mut Tx, closed: bool, old: Time) -> Result<()> {
    let without = "AS going INDEXED BY turns_active WHERE status = 'running'
        AND NOT EXISTS (SELECT 1 FROM runs WHERE id = going.thread)";
    for turn in tx.rows::<Turn>(without, [])? {
        let is_ours = turn.execution.operation == Some(Operation::Resume);
        // One that waits for its next try is as old as that.
        let retry = tx.get::<Thread>(turn.thread_id)?.retry;
        let is_old = retry.map(|retry| retry.at).or(turn.started_at).is_some_and(|at| at <= old);
        if !(is_old || closed && is_ours) || import::is_coming(tx, turn.thread_id)? {
            continue;
        }
        team::cut(tx, turn.thread_id)?;
        let again = if closed { Again::Closed } else { Again::IfAsked };
        give_up(tx, turn.thread_id)?;
        lost(tx, turn.thread_id, "Boite was restarted before its agent began.", again)?;
    }
    let planned = r#"SELECT what ->> '$.Retry' FROM timers WHERE what LIKE '{"Retry"%'"#;
    for id in tx.all(planned, [], |row| row.get::<_, ThreadId>(0))? {
        let retry = tx.find::<Thread>(id)?.and_then(|thread| thread.retry);
        if retry.is_some_and(|retry| retry.kind == RetryKind::AutoContinue && retry.at <= old) {
            give_up(tx, id)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_absence_is_too_long_from_its_last_moment_on() {
        const HOUR: i64 = 3_600_000;
        let now = Time(1_000 * HOUR);
        let hours = [(Absence::Hour, 1), (Absence::SixHours, 6), (Absence::Day, 24), (Absence::Week, 168)];
        for (longest, hours) in hours {
            let goes_on = |ago: i64| Time(now.0 - ago) > limit(longest, now);
            assert!(goes_on(hours * HOUR - 1) && !goes_on(hours * HOUR), "{longest:?}");
        }
        assert!(now <= limit(Absence::Never, now), "it was seen this very moment");
        assert!(Time(1) > limit(Absence::Always, now));
    }

    #[test]
    fn those_that_come_back_start_one_after_the_other() {
        let mut returning = Returning::default();
        let [one, two, three, late, new] = [(); 5].map(|()| ThreadId::new());
        returning.expect([one, two, three, late]);
        let now = Instant::now();
        let places = [one, two, three, new, one].map(|thread| returning.place(thread, now));
        assert_eq!(places, [Some(now), Some(now + GAP), Some(now + 2 * GAP), None, None], "each of them once");
        let later = now + 60 * GAP;
        assert_eq!(returning.place(late, later), Some(later), "nobody is before it any more");
    }

    #[test]
    fn a_start_opens_no_turn_that_ended() {
        let plan = Db::empty().plan(BUSY);
        assert!(plan.contains("turns USING INDEX turns_active") && !plan.contains("turns_thread"), "{plan}");
    }
}
