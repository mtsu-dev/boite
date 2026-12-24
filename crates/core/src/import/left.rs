//! How the Boite before this one ended, and what it would have gone on with by itself.

use super::{Old, rows};
use crate::{
    error::Result,
    turns::{self, Arrival},
};
use api::{
    ThreadId, Time, TurnId,
    threads::{Thread, Wake},
    turns::{Recovery, Retry, RetryKind, TurnStatus},
};
use rusqlite::OptionalExtension;
use serde::{Deserialize, de::DeserializeOwned};
use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};

/// What was under way is taken up without asking anybody if that Boite ended this recently.
const RECENT: Duration = turns::ABSENCE;

/// What the old Boite would have gone on with by itself.
#[derive(Default)]
pub struct Left {
    /// It ended a moment ago, and not because somebody had closed it.
    pub is_recent: bool,
    is_closed: bool,
    /// The turns it cut when it ended, to be taken up by the next one.
    pub cut: HashMap<TurnId, TurnStatus>,
    /// The conversations of those that were at work, not of those that waited.
    handed: HashSet<ThreadId>,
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
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Plan {
    reason: String,
    turn_id: TurnId,
    at: Time,
    resets_at: Option<Time>,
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
        let old = Time::now() - RECENT;
        let is_recent = last.is_some_and(|last| last > old);
        let cut = self.beside::<(ThreadId, TurnId, TurnStatus)>("what it cut", rows::CUT, [old])?;
        let at_work = cut.iter().filter(|(.., was)| *was == TurnStatus::Running);
        Ok(Left {
            is_recent,
            is_closed: self.setting::<Option<Time>>("auto-continue-stopped")?.is_some(),
            handed: at_work.map(|(thread, ..)| *thread).collect(),
            cut: cut.into_iter().map(|(_, turn, was)| (turn, was)).collect(),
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
    pub(super) fn arrival(&self, id: ThreadId) -> Result<Arrival> {
        let plan = self.left.resumes.get(&id).and_then(|resumed| resumed.plan.clone());
        let retry = plan.map(|Plan { reason, turn_id, at, resets_at }| {
            let kind = if reason == "limit" { RetryKind::UsageLimit } else { RetryKind::AutoContinue };
            Retry { kind, turn_id, at, attempt: 1, attempts: 1, resets_at }
        });
        let Left { is_recent, is_closed, .. } = self.left;
        let answers = self.kept::<Unheard>("deferred-answers", id)?.held;
        let is_handed = self.left.handed.contains(&id);
        Ok(Arrival { is_recent, is_closed, is_handed, retry, answers, work: self.running(id)? })
    }
}
