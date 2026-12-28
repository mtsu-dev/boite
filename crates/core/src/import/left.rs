//! How the Boite before this one ended, and what it would have gone on with by itself.

use super::{Old, rows};
use crate::{
    background,
    error::Result,
    store::Db,
    turns::{self, Arrival, Cause},
};
use api::{
    ThreadId, Time, TurnId,
    threads::{Thread, Wake},
    turns::{Recovery, Retry, RetryKind, Turn, TurnStatus},
};
use rusqlite::OptionalExtension;
use serde::{Deserialize, de::DeserializeOwned};
use std::{collections::HashMap, time::Duration};

/// How long before its end that Boite may have left somebody to hear of what is over. It told them at once, or the news
/// waited for a person since.
const NEWS: Duration = Duration::from_secs(60 * 60);

/// What the old Boite would have gone on with by itself.
#[derive(Default)]
pub struct Left {
    /// It ended not longer ago than [the person allows](turns::since).
    pub is_recent: bool,
    is_closed: bool,
    /// Whoever has not heard of what was over by then never will.
    pub told: Time,
    /// The turns it cut when it ended, to be taken up by the next one.
    pub cut: HashMap<TurnId, TurnStatus>,
    /// The conversations of those that were at work, not of those that waited, and when it cut them.
    handed: HashMap<ThreadId, Time>,
    snoozes: HashMap<ThreadId, Snooze>,
    wakes: HashMap<ThreadId, Woken>,
    resumes: HashMap<ThreadId, Resumed>,
}

#[derive(Deserialize)]
struct Snooze {
    until: Time,
}

#[derive(Deserialize)]
struct Woken {
    wake: Option<Wake>,
}

#[derive(Clone, Deserialize)]
struct Resumed {
    plan: Option<Plan>,
    recovery: Option<Recovery>,
    /// How often in a row it went on already. A limit is not counted.
    #[serde(default)]
    streak: usize,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Plan {
    reason: Reason,
    turn_id: TurnId,
    at: Time,
    resets_at: Option<Time>,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Reason {
    Limit,
    Error,
    Crash,
    Compaction,
    Background,
}

/// What a person answered, which the agent had no moment to hear.
#[derive(Default, Deserialize)]
struct Unheard {
    held: Vec<String>,
}

impl Left {
    /// What was to become of a conversation by itself.
    pub fn plans(&self, thread: &mut Thread) {
        let id = thread.id;
        thread.snoozed_until = self.snoozes.get(&id).filter(|_| !thread.archived).map(|snooze| snooze.until);
        thread.wake = self.wakes.get(&id).and_then(|woken| woken.wake.clone());
        thread.recovery = self.resumes.get(&id).and_then(|resumed| resumed.recovery.clone());
    }
}

impl Old {
    pub(super) fn was_left(&self) -> Result<Left> {
        let last = "SELECT ts FROM events ORDER BY id DESC LIMIT 1";
        let last = self.db.query_row(last, [], |row| row.get::<_, Time>(0)).optional()?;
        let old = self.app.read(|view| turns::since(view, Time::now()))?;
        let is_recent = last.is_some_and(|last| last > old);
        let cut = self.beside::<(ThreadId, TurnId, TurnStatus, Option<Time>)>("what it cut", rows::CUT, [old])?;
        let at_work = cut.iter().filter(|(_, _, was, _)| *was == TurnStatus::Running);
        Ok(Left {
            is_recent,
            told: last.unwrap_or_default() - NEWS,
            is_closed: self.setting::<Option<Time>>("auto-continue-stopped")?.is_some(),
            handed: at_work.map(|(thread, .., at)| (*thread, at.unwrap_or_else(Time::now))).collect(),
            cut: cut.into_iter().map(|(_, turn, was, _)| (turn, was)).collect(),
            snoozes: self.by_thread("thread-snoozes")?,
            wakes: self.by_thread("scheduled-wakes")?,
            resumes: self.by_thread("resumes")?,
        })
    }

    /// What a setting says of each conversation.
    fn by_thread<T: DeserializeOwned>(&self, key: &str) -> Result<HashMap<ThreadId, T>> {
        let sql = "SELECT json_array(one.key, json(one.value)) FROM settings, json_each(settings.value) AS one
            WHERE settings.key = ?1 AND one.type = 'object'";
        Ok(self.beside::<(ThreadId, T)>(key, sql, [key])?.into_iter().collect())
    }

    /// How a conversation was left that is whole now.
    pub(super) fn arrival(&self, db: &Db, id: ThreadId) -> Result<Arrival> {
        let Left { is_recent, is_closed, .. } = self.left;
        let answers = self.kept::<Unheard>("deferred-answers", id)?.held;
        let handed = self.left.handed.get(&id).copied();
        let planned = self.planned(db, id)?;
        Ok(Arrival { is_recent, is_closed, handed, planned, answers, work: self.running(id)? })
    }

    /// When it was to go on, and after what, but for a limit.
    fn planned(&self, db: &Db, id: ThreadId) -> Result<Option<(Retry, Option<Cause>)>> {
        let Some(Resumed { plan: Some(plan), streak, .. }) = self.left.resumes.get(&id) else { return Ok(None) };
        let Plan { reason, turn_id, at, resets_at } = *plan;
        let Some(turn) = db.find::<Turn>(turn_id)? else { return Ok(None) };
        let cause = match reason {
            Reason::Limit => None,
            Reason::Error => Some(Cause::Error(turn.error.unwrap_or_else(|| "unknown error".into()))),
            Reason::Crash => Some(Cause::Crash),
            Reason::Compaction => Some(Cause::Compaction),
            // Or it was a team that the crash had paused, and nothing of the agent itself.
            Reason::Background => {
                Some(background::left_by(db, &turn)?.map_or(Cause::Crash, |(names, why)| Cause::Work(names, why)))
            }
        };
        let (kind, attempt, attempts) = match cause {
            None => (RetryKind::UsageLimit, 1, 1),
            Some(_) => (RetryKind::AutoContinue, streak + 1, turns::TRIES.len()),
        };
        Ok(Some((Retry { kind, turn_id, at, attempt, attempts, resets_at }, cause)))
    }
}
