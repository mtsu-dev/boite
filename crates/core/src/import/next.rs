//! The first start in the folder of the Boite that had it before: this core is what that one became.
//!
//! Every conversation is on the list before the core serves, with its turns, so nothing looks lost. What was said in it
//! follows behind, or at once when somebody [asks](super::coming) for it. With the last of its words it goes on where
//! it was: a prompt that waited is sent, a turn that was cut is taken up, a goal, a workflow or a watch goes on.
//!
//! Each of these is one change, and the [mark](super::mark) of a conversation says how far it is. So a core that stops
//! anywhere goes on from there, and a disk that is full only makes the rest wait.

use super::{DONE, Old, is_due, mark, moved, rows};
use crate::{
    error::{Result, log, refuse},
    messages, mochis, projects,
    store::Tx,
    threads, titles, transcripts,
    turns::{self, Arrival},
};
use api::{
    ThreadId, Time, TurnId,
    threads::{Thread, ThreadStatus, Wake},
    turns::{Recovery, Retry, RetryKind, Turn, TurnStatus},
};
use rusqlite::OptionalExtension;
use serde::{Deserialize, de::DeserializeOwned};
use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};

/// The mark of a conversation that is on the list, without what was said in it.
pub const OUTLINE: Time = Time(0);
/// How many of them one change writes.
const OUTLINES: usize = 200;
/// What the disk keeps free for everything else.
const ROOM: u64 = 200 << 20;
/// How long it rests when it cannot go on by itself.
const PAUSE: Duration = Duration::from_secs(60);
/// What was under way is taken up without asking anybody if that Boite ended this recently.
const RECENT: Duration = turns::ABSENCE;

/// What the old Boite would have gone on with by itself.
#[derive(Default)]
pub struct Left {
    /// It ended a moment ago, and not because somebody had closed it.
    pub is_recent: bool,
    is_closed: bool,
    /// The turns it cut when it ended, to be taken up by the next one.
    cut: HashMap<TurnId, TurnStatus>,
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

#[derive(Default, Deserialize)]
struct Handoff {
    at: Time,
    turns: Vec<Cut>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Cut {
    turn_id: TurnId,
    was: TurnStatus,
    /// The one that took it up already.
    admitted_turn_id: Option<TurnId>,
}

/// A conversation without its words.
struct Outline {
    thread: Thread,
    turns: Vec<Turn>,
    mochi: Option<mochis::Former>,
    /// The conversation it was deleted with, and when.
    trash: Option<(ThreadId, Time)>,
}

/// The one it was deleted with, when, and whether it was archived before.
type Deleted = (ThreadId, ThreadId, Time, bool);

impl Old {
    pub(super) fn was_left(&self) -> Result<Left> {
        let last = "SELECT ts FROM events ORDER BY id DESC LIMIT 1";
        let last = self.db.query_row(last, [], |row| row.get::<_, Time>(0)).optional()?;
        let old = Time::now() - RECENT;
        let is_recent = last.is_some_and(|last| last > old);
        let handoff = self.setting::<Handoff>("restart-handoff")?;
        let cut = handoff.turns.into_iter().filter(|cut| handoff.at > old && cut.admitted_turn_id.is_none());
        Ok(Left {
            is_recent,
            is_closed: self.setting::<Option<Time>>("auto-continue-stopped")?.is_some(),
            cut: cut.map(|cut| (cut.turn_id, cut.was)).collect(),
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

    /// Puts every conversation on the list, and says which are still to come.
    pub(super) fn outlines(&self) -> Result<()> {
        let ids = self.ids()?;
        let trash = self.beside::<Deleted>("a conversation in the trash", rows::TRASH, [])?;
        let trash = trash.into_iter().map(|gone| (gone.0, gone)).collect::<HashMap<_, _>>();
        for some in ids.chunks(OUTLINES) {
            let mut outlines = vec![];
            for id in some {
                match self.outline(*id, trash.get(id)) {
                    Ok(outline) => outlines.extend(outline),
                    Err(error) => self.stays(id, error.into_anyhow())?,
                }
            }
            if !outlines.is_empty() {
                self.room()?;
            }
            self.app.write(|tx| outlines.into_iter().try_for_each(|outline| outline.write(tx)))?;
        }
        self.app.write(threads::tidy)?;
        // It erases these when it ends, unless it had no time to.
        let private = "SELECT json_array(account_id, session_id) FROM threads
            WHERE coalesce(incognito, 0) AND session_id IS NOT NULL";
        let private = self.beside("what an incognito conversation left", private, [])?;
        transcripts::leave(self.app, private.into_iter().collect());
        let queued = "SELECT json_quote(id) FROM composer_records WHERE section = 'inputs' AND value IS NOT NULL";
        self.rows::<String>(queued, [])?.iter().try_for_each(|id| self.draft("inputs", id))?;

        let left = "SELECT substr(id, 10) FROM documents WHERE id LIKE 'imported:thr%' AND data = '0'";
        let left = self.app.read(|view| view.all(left, [], |row| row.get(0)))?;
        let left = left.into_iter().collect::<HashSet<ThreadId>>();
        let first = self.rows::<String>(rows::UNDER_WAY, [])?;
        let first = first.iter().filter_map(|id| id.parse().ok()).collect::<HashSet<ThreadId>>();
        let mut order = ids.into_iter().filter(|id| left.contains(id)).collect::<Vec<_>>();
        // The others stay as they were: those that a person sees first, first.
        order.sort_by_key(|id| !first.contains(id));
        log!(Info, "import: the words of {} conversations are to come", order.len());
        self.app.coming.expect(order);
        Ok(())
    }

    fn outline(&self, id: ThreadId, trash: Option<&Deleted>) -> Result<Option<Outline>> {
        let Some(mut thread) = self.thread(id)? else { return Ok(None) };
        if !self.app.read(|view| is_due(view, id, moved(view, id)?, thread.updated_at))? {
            return Ok(None);
        }
        let mut turns = self.turns(&thread)?;
        for turn in &mut turns {
            if let Some(was) = self.left.cut.get(&turn.id).filter(|_| trash.is_none()) {
                (turn.status, turn.finished_at, turn.error) = (*was, None, None);
            }
        }
        let active = turns.iter().find(|turn| matches!(turn.status, TurnStatus::Running | TurnStatus::Queued));
        if let Some(turn) = active {
            let is_running = turn.status == TurnStatus::Running;
            thread.status = if is_running { ThreadStatus::Running } else { ThreadStatus::Queued };
            thread.running_since = turn.started_at.filter(|_| is_running);
        }
        thread.last_user_message_at = self.db.prepare_cached(rows::LAST_SAID)?.query_row([id], |row| row.get(0))?;
        thread.snoozed_until = self.left.snoozes.get(&id).filter(|_| !thread.archived).map(|snooze| snooze.until);
        thread.wake = self.left.wakes.get(&id).and_then(|woken| woken.wake.clone());
        thread.recovery = self.left.resumes.get(&id).and_then(|resumed| resumed.recovery.clone());
        if let Some(at) = thread.project_id.and_then(|project| self.gone.get(&project)) {
            thread.archived_at = thread.archived_at.or(Some(*at));
            thread.archived = true;
        }
        if let Some((.., was_archived)) = trash {
            thread.archived = *was_archived;
        }
        let mochi = thread.agent_session_id.map(|session| self.mochi(session)).transpose()?.flatten();
        Ok(Some(Outline { thread, turns, mochi, trash: trash.map(|(_, root, at, _)| (*root, *at)) }))
    }

    /// Brings in what was said in every conversation, on a thread of its own. Says how many came.
    pub(super) fn follow(&self) -> Result<usize> {
        self.spent()?;
        projects::find_icons(self.app)?;
        let mut brought = 0;
        while let Some(id) = self.app.coming.next() {
            match self.room().and_then(|()| self.arrive(id)) {
                Ok(()) => brought += 1,
                Err(error) => {
                    let why = error.problem().message;
                    log!("import: it stopped, and tries again in a minute: {:?}", error.into_anyhow());
                    self.app.coming.stop(id, why, PAUSE);
                }
            }
        }
        self.archive()?;
        let whole = self.whole()?;
        self.app.write(|tx| tx.put_document(DONE, &whole))?;
        Ok(brought)
    }

    fn room(&self) -> Result<()> {
        if host::room(&self.app.dir).is_some_and(|free| free < ROOM) {
            refuse!(
                "The disk is full, so what was said before in your conversations cannot come in. Free {} MB, and it does.",
                ROOM >> 20
            );
        }
        Ok(())
    }

    /// Brings in what was said in one conversation, unless it is here or on its way, and has it go on.
    fn arrive(&self, id: ThreadId) -> Result<()> {
        if !self.app.coming.begin(id) {
            return Ok(());
        }
        for helper in self.rows::<ThreadId>(rows::HELPERS, [id])? {
            self.arrive(helper)?;
        }
        if let Err(error) = self.bring(id) {
            self.stays(id, error.into_anyhow())?;
            // Without the rest, but not at work for ever.
            self.app.write(|tx| self.came_in(tx, id))?;
        }
        self.app.coming.arrived(id);
        Ok(())
    }

    fn bring(&self, id: ThreadId) -> Result<()> {
        self.app.write(|tx| messages::remove_former(tx, id))?;
        self.all_said(id)?;
        let thread = self.app.read(|view| view.find::<Thread>(id))?;
        let beside = thread.map(|thread| self.what_is_beside(&thread)).transpose()?;
        self.app.write(|tx| {
            beside.map_or(Ok(()), |beside| beside.take_over(tx, id))?;
            self.came_in(tx, id)
        })
    }

    /// The change that has the last of a conversation. One that is in the trash has nothing to go on with.
    fn came_in(&self, tx: &mut Tx, id: ThreadId) -> Result<()> {
        let (thread, now) = (tx.find::<Thread>(id)?, tx.now);
        tx.put_document(&mark(id), &thread.as_ref().map_or(now, |thread| thread.updated_at))?;
        if thread.is_none_or(|thread| thread.archived) {
            return turns::lost(tx, id, turns::UPDATED, turns::Again::IfAsked);
        }
        let plan = self.left.resumes.get(&id).and_then(|resumed| resumed.plan.clone());
        let retry = plan.map(|Plan { reason, turn_id, at, resets_at }| {
            let kind = if reason == "limit" { RetryKind::UsageLimit } else { RetryKind::AutoContinue };
            Retry { kind, turn_id, at, attempt: 1, attempts: 1, resets_at }
        });
        let Left { is_recent, is_closed, .. } = self.left;
        titles::consider(tx, id)?;
        turns::came_in(tx, id, Arrival { is_recent, is_closed, retry })
    }

    /// Between two steps of a conversation: another that somebody waits for goes first.
    pub(super) fn give_way(&self) -> Result<()> {
        while let Some(id) = self.app.coming.wanted().filter(|_| self.goes_on()) {
            self.arrive(id)?;
        }
        Ok(())
    }
}

impl Outline {
    fn write(self, tx: &mut Tx) -> Result<()> {
        let Self { thread, turns, mochi, trash } = self;
        let id = thread.id;
        for turn in turns {
            let status = if trash.is_some() && turn.finished_at.is_none() { TurnStatus::Stopped } else { turn.status };
            tx.put(&Turn { status, ..turn })?;
        }
        match trash {
            None => tx.put(&thread)?,
            Some((root, at)) => threads::take_over_deleted(tx, &thread, root, at)?,
        }
        mochi.map_or(Ok(()), |mochi| mochis::take_over(tx, mochi, true))?;
        tx.put_document(&mark(id), &OUTLINE)
    }
}
