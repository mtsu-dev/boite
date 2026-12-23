//! The first start in the folder of the Boite that had it before: this core is what that one became.
//!
//! Every conversation is on the list before the core serves, with the turns that are under way, so nothing looks lost.
//! What was said in it follows behind with its other turns, or at once when somebody [asks](super::coming) for it. With
//! the last of its words it goes on where it was: a prompt that waited is sent, a turn that was cut is taken up, a goal,
//! a workflow or a watch goes on. What was said in one that is [in the trash](super::trash) stays there.
//!
//! Each of these is one change, and the [mark](super::marks) of a conversation says how far it is. So a core that stops
//! anywhere goes on from there, and a disk that is full only makes the rest wait.

use super::{
    Old,
    marks::{ASLEEP, DONE, OUTLINE, came, mark, moved, without_words},
    rows,
    trash::{in_trash, is_deleted, is_known},
};
use crate::{
    error::{Result, log},
    messages, mochis,
    store::{Db, Tx},
    team, threads, titles, transcripts,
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

/// How many of them one change writes.
const OUTLINES: usize = 200;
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
    /// Those under way.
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
        let first = self.beside::<Option<String>>("what was under way", rows::UNDER_WAY, [])?;
        let first = first.iter().flatten().filter_map(|id| id.parse().ok()).collect::<HashSet<ThreadId>>();
        for some in ids.chunks(OUTLINES) {
            let mut outlines = vec![];
            for id in some {
                match self.outline(*id, trash.get(id), first.contains(id)) {
                    Ok(outline) => outlines.extend(outline),
                    Err(error) => self.stays(id, error.into_anyhow())?,
                }
            }
            if !outlines.is_empty() {
                self.room()?;
            }
            self.app.write(|tx| outlines.into_iter().try_for_each(|outline| outline.write(tx)))?;
        }
        // It erases these when it ends, unless it had no time to.
        let private = "SELECT json_array(account_id, session_id) FROM threads
            WHERE coalesce(incognito, 0) AND session_id IS NOT NULL";
        let private = self.beside("what an incognito conversation left", private, [])?;
        transcripts::leave(self.app, private.into_iter().collect());
        let queued = "SELECT json_quote(id) FROM composer_records WHERE section = 'inputs' AND value IS NOT NULL";
        self.rows::<String>(queued, [])?.iter().try_for_each(|id| self.draft("inputs", id))?;

        let (left, asleep) = self.app.read(|view| without_words(view))?;
        let mut order = ids.into_iter().filter(|id| left.contains(id)).collect::<Vec<_>>();
        // The others stay as they were: those that a person sees first, first.
        order.sort_by_key(|id| !first.contains(id));
        log!(Info, "import: {} conversations are to come", order.len());
        self.app.coming.expect(order, first, asleep);
        Ok(())
    }

    fn outline(&self, id: ThreadId, trash: Option<&Deleted>, is_under_way: bool) -> Result<Option<Outline>> {
        let Some(mut thread) = self.thread(id)? else { return Ok(None) };
        if !self.app.read(|view| is_next(view, id, thread.updated_at, trash.is_some()))? {
            return Ok(None);
        }
        let mut turns = if is_under_way && trash.is_none() { self.turns_left(&thread)? } else { vec![] };
        turns.retain(|turn| matches!(turn.status, TurnStatus::Running | TurnStatus::Queued));
        if let Some(turn) = turns.first() {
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

    /// The turns of a conversation. Those that were cut when that Boite ended are under way again.
    fn turns_left(&self, thread: &Thread) -> Result<Vec<Turn>> {
        let mut turns = self.turns(thread)?;
        for turn in &mut turns {
            if let Some(was) = self.left.cut.get(&turn.id) {
                (turn.status, turn.finished_at, turn.error) = (*was, None, None);
            }
        }
        Ok(turns)
    }

    /// Brings in what was said in every conversation that is not in the trash, on a thread of its own. Says how many
    /// came.
    pub(super) fn follow(&self) -> Result<usize> {
        let coming = &self.app.coming;
        let (mut brought, mut has_others, mut is_told) = (0, false, false);
        loop {
            let has_spare = self.has_spare();
            if let Some((id, is_asked)) = coming.next(has_spare) {
                brought += usize::from(self.take(id, is_asked));
                continue;
            }
            // Nobody waits for these, so they hold up no conversation.
            has_others = has_others || self.others();
            if has_others && coming.is_empty() {
                break;
            }
            if !has_spare && !is_told {
                log!("import: the disk is nearly full: the other conversations come once it has room, or when opened");
                is_told = true;
            }
            coming.rest(PAUSE);
        }
        let gone = self.app.write(|tx| {
            let before = in_trash(tx)?;
            threads::tidy(tx)?;
            Ok(before - in_trash(tx)?)
        })?;
        if gone > 0 {
            log!("import: {gone} conversations left the trash: the settings keep none that was deleted that long ago");
        }
        let whole = self.whole()?;
        self.app.write(|tx| tx.put_document(DONE, &whole))?;
        log!(Info, "import: the words of {} conversations in the trash stay in that journal", coming.asleep());
        Ok(brought)
    }

    /// Brings in one, with its words unless it is in the trash and nobody `is_asked` for it. Says whether they came.
    /// When nothing can come in, whoever waits is told why.
    pub(super) fn take(&self, id: ThreadId, is_asked: bool) -> bool {
        let comes = || {
            self.room()?;
            let comes = is_asked || !self.app.read(|view| is_deleted(view, id))?;
            if comes { self.arrive(id) } else { self.lay_down(id) }.map(|()| comes)
        };
        comes().unwrap_or_else(|error| {
            let why = error.problem().message;
            log!("import: it stopped, and tries again in a minute: {:?}", error.into_anyhow());
            self.app.coming.stop(Some(id), why);
            self.app.coming.rest(PAUSE);
            false
        })
    }

    /// What was spent in conversations that are gone, and those that were packed. Whether all of it is here.
    fn others(&self) -> bool {
        let done = self.spent().and_then(|()| self.archive());
        done.inspect_err(|error| log!("import: not all is here, and it tries again in a minute: {error:?}")).is_ok()
    }

    /// Brings in what was said in one conversation, unless it is here or on its way, and has it go on.
    fn arrive(&self, id: ThreadId) -> Result<()> {
        if !self.app.coming.begin(id) {
            return Ok(());
        }
        for helper in self.rows::<ThreadId>(rows::HELPERS, [id])? {
            self.arrive(helper)?;
        }
        let turns = match self.all_turns(id) {
            Ok(turns) => turns,
            Err(error) => self.stays(format!("a turn of {id}"), error.into_anyhow()).map(|()| vec![])?,
        };
        if let Err(error) = self.bring(id, &turns) {
            self.stays(id, error.into_anyhow())?;
            // Without the rest, but not at work for ever.
            self.app.write(|tx| self.came_in(tx, id, &turns))?;
        }
        self.app.coming.arrived(id);
        Ok(())
    }

    /// The turns of a conversation, and of those that worked for it and are still to come: they are shown with it, and
    /// what each was asked.
    fn all_turns(&self, id: ThreadId) -> Result<Vec<Turn>> {
        let mut children = self.rows::<ThreadId>(rows::CHILDREN, [id])?;
        children.retain(|child| self.app.coming.is_left(*child));
        let given = children.iter().map(|child| Ok((*child, self.given(*child)?))).collect::<Result<Vec<_>>>()?;
        if !given.is_empty() {
            self.app.write(|tx| given.into_iter().try_for_each(|(id, given)| team::take_over(tx, id, None, given)))?;
        }
        let mut turns = vec![];
        for id in [id].into_iter().chain(children) {
            if let Some(thread) = self.thread(id)? {
                turns.extend(self.turns_left(&thread)?);
            }
        }
        Ok(turns)
    }

    fn bring(&self, id: ThreadId, turns: &[Turn]) -> Result<()> {
        self.app.write(|tx| messages::remove_former(tx, id))?;
        self.all_said(id)?;
        let thread = self.app.read(|view| view.find::<Thread>(id))?;
        let beside = thread.map(|thread| self.what_is_beside(&thread)).transpose()?;
        self.app.write(|tx| {
            if is_known(tx, id)? {
                beside.map_or(Ok(()), |beside| beside.take_over(tx, id))?;
            }
            self.came_in(tx, id, turns)
        })
    }

    /// Writes the turns of conversations, but for those that are here already.
    pub(super) fn turns_in(&self, tx: &mut Tx, turns: &[Turn]) -> Result<()> {
        for turn in turns {
            // One that is under way came with the row. What one used that is forgotten is counted already.
            if tx.find::<Turn>(turn.id)?.is_some() || !is_known(tx, turn.thread_id)? {
                continue;
            }
            if turn.finished_at.is_none() && tx.find::<Thread>(turn.thread_id)?.is_none() {
                let finished_at = turn.started_at.or(Some(turn.queued_at));
                tx.put(&Turn { status: TurnStatus::Stopped, finished_at, ..turn.clone() })?;
            } else {
                tx.put(turn)?;
            }
        }
        Ok(())
    }

    /// The change that has the last of a conversation. One that is in the trash, or just was, has nothing to go on with.
    fn came_in(&self, tx: &mut Tx, id: ThreadId, turns: &[Turn]) -> Result<()> {
        self.turns_in(tx, turns)?;
        let (now, was_asleep) = (tx.now, came(tx, id)? == Some(ASLEEP));
        let thread = tx.find::<Thread>(id)?.filter(|_| !was_asleep);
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
        turns::came_in(tx, id, Arrival { is_recent, is_closed, retry })?;
        // What it was yet to be told waited for it to be here.
        mochis::of_thread(tx, id)?.map_or(Ok(()), |mochi| mochis::consider(tx, mochi.profile.id))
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
        match trash {
            None => threads::take_over(tx, &thread)?,
            Some((root, at)) => threads::take_over_deleted(tx, &thread, root, at)?,
        }
        // Those of a conversation that went on there come once more, with its words.
        tx.execute("DELETE FROM turns WHERE thread = ?1", [id])?;
        turns.iter().try_for_each(|turn| tx.put(turn))?;
        mochi.map_or(Ok(()), |mochi| mochis::take_over(tx, mochi, true))?;
        tx.put_document(&mark(id), &OUTLINE)
    }
}

/// Whether the row of a conversation is to come in: it never did, or something became of it there, and nothing here.
/// That Boite changed it last at `there`, and has it in the trash or not.
fn is_next(db: &Db, id: ThreadId, there: Time, is_deleted: bool) -> Result<bool> {
    let Some(came) = came(db, id)? else { return Ok(true) };
    let trash = "SELECT data ->> 'updatedAt', at FROM trash WHERE id = ?1";
    let trash = db.all(trash, [id], |row| Ok((row.get::<_, Time>(0)?, row.get::<_, Time>(1)?)))?.pop();
    let (here, is_untouched) = match (moved(db, id)?, trash) {
        // One that came in the trash has the time at which it did, or is still asleep.
        (Some(here), _) => (here, came == here || came == OUTLINE),
        (None, Some((here, deleted))) => (here, deleted <= came || came <= ASLEEP),
        // It was erased here.
        (None, None) => return Ok(false),
    };
    Ok(is_untouched && (here < there || is_deleted != trash.is_some()))
}
