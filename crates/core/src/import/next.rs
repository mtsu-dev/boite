//! The first start in the folder of the Boite that had it before: this core is what that one became.
//!
//! Every conversation is on the list before the core serves, with the turns that are under way, so nothing looks lost.
//! What was said in it follows behind with its other turns, or at once when somebody [asks](super::coming) for it. With
//! the last of its words it goes on where it was: a prompt that waited is sent, a turn that was cut is taken up, a goal,
//! a workflow or a watch goes on. What was said in one that is [in the trash](super::trash) comes last.
//!
//! Each of these is one change, and the [mark](super::marks) of a conversation says how far it is. So a core that stops
//! anywhere goes on from there, and a disk that is full only makes the rest wait.

use super::{
    Old,
    marks::{ASLEEP, DONE, OUTLINE, WORDS, came, in_parts, mark, moved},
    notice, rows,
    trash::{is_deleted, is_known},
};
use crate::{
    background, council,
    error::{Result, log},
    goals, messages, mochis, order, pulls,
    store::{Db, Tx},
    talk, team, threads, titles, transcripts, turns, workflows,
};
use api::{
    ThreadId, Time,
    threads::{Thread, ThreadStatus},
    turns::{Turn, TurnStatus},
};
use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};

/// How many of them one change writes.
const OUTLINES: usize = 200;
/// How long it rests when it cannot go on by itself.
const PAUSE: Duration = Duration::from_secs(60);
/// What is said of work that was yet to come when its conversation left the list.
const PUT_AWAY: &str = "Stopped when the thread was deleted or its project removed.";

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
        self.desks()?;
        self.afar()?;
        // It erases these when it ends, unless it had no time to.
        let private = "SELECT json_array(isolation_dir, session) FROM (
              SELECT account_id AS account, session_id AS session FROM threads
              WHERE incognito = 1 AND session_id IS NOT NULL
              UNION SELECT saved.key, saved.value ->> 'sessionId' FROM threads
              JOIN settings ON settings.key = 'account-sessions:' || threads.id,
              json_each(settings.value, '$.saved') AS saved WHERE incognito = 1
            ) JOIN accounts ON accounts.id = account";
        let private = self.beside("what an incognito conversation left", private, [])?;
        transcripts::leave(self.app, private.into_iter().collect());
        let queued = "SELECT json_quote(id) FROM composer_records WHERE section = 'inputs' AND value IS NOT NULL";
        self.beside::<String>("what waits to be sent", queued, [])?
            .iter()
            .try_for_each(|id| self.draft("inputs", id))?;

        let [left, asleep, apart] = self.app.read(|view| in_parts(view))?;
        let mut order = ids.into_iter().filter(|id| left.contains(id)).collect::<Vec<_>>();
        // The others stay as they were: those that a person sees first, first.
        order::by_key(&mut order, |id| !first.contains(id));
        log!(Info, "import: {} conversations are to come", order.len());
        self.app.coming.expect(order, first, [asleep, apart]);
        Ok(())
    }

    fn outline(&self, id: ThreadId, trash: Option<&Deleted>, is_under_way: bool) -> Result<Option<Outline>> {
        let Some(mut thread) = self.thread(id)? else { return Ok(None) };
        if !self.app.read(|view| is_next(view, id, thread.updated_at, trash.is_some()))? {
            return if trash.is_none() { self.both(&thread) } else { Ok(()) }.map(|()| None);
        }
        let mut turns = if is_under_way && trash.is_none() { self.turns_left(&thread)? } else { vec![] };
        if self.is_pass(&thread) {
            log!("import: {id}, a pass of a mochi, was under way: it is over, and the next one looks again");
            (thread.archived, thread.archived_at) = (true, Some(Time::now()));
        }
        turns.retain(|turn| matches!(turn.status, TurnStatus::Running | TurnStatus::Queued));
        if let Some(turn) = turns.first() {
            let is_running = turn.status == TurnStatus::Running;
            thread.status = if is_running { ThreadStatus::Running } else { ThreadStatus::Queued };
            thread.running_since = turn.started_at.filter(|_| is_running);
            if is_running {
                thread.waited = turn.waited.or(Some(0));
                thread.waiting_since = self.beside("since when a turn waits", rows::WAITS, [turn.id])?.pop();
            }
        }
        thread.last_user_message_at = self.db.prepare_cached(rows::LAST_SAID)?.query_row([id], |row| row.get(0))?;
        self.left.plans(&mut thread);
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

    /// Whether it is a pass that a mochi had going: its core waited for the answer, which nobody else can read.
    fn is_pass(&self, thread: &Thread) -> bool {
        !thread.archived && self.passes.contains(&thread.id)
    }

    /// The turns of a conversation. Those that were cut when that Boite ended are under way again, but for those of a
    /// pass.
    fn turns_left(&self, thread: &Thread) -> Result<Vec<Turn>> {
        let mut turns = self.turns(thread)?;
        if self.is_pass(thread) {
            return Ok(turns);
        }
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
        let (coming, started) = (&self.app.coming, Instant::now());
        let (mut brought, mut has_others, mut is_told) = (0, false, false);
        loop {
            let lacks = self.lacks();
            let has_spare = lacks == 0;
            notice::tell(self.app, notice::reason(coming.is_empty(), lacks, started.elapsed()));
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
        self.app.write(threads::watch)?;
        let gone = threads::tidy(self.app)?;
        if gone > 0 {
            log!("import: {gone} conversations left the trash: the settings keep none that was deleted that long ago");
        }
        // Whether a child is over is only known with its turns and its letters.
        team::sweep(self.app);
        let whole = self.whole()?;
        self.app.write(|tx| {
            // What was spent comes with no conversation.
            self.lacks_some(tx)?;
            tx.put_document(DONE, &whole)
        })?;
        log!(Info, "import: the words of {} conversations in the trash come now", coming.asleep());
        Ok(brought)
    }

    /// Brings in one, with its words unless it is in the trash and nobody `is_asked` for it. Says whether they came.
    /// When nothing can come in, whoever waits is told why.
    pub(super) fn take(&self, id: ThreadId, is_asked: bool) -> bool {
        self.comes(id, is_asked).unwrap_or_else(|error| {
            if self.app.ending.borrow().is_some() {
                return false;
            }
            let why = error.problem().message;
            log!("import: it stopped, and tries again in a minute: {:?}", error.into_anyhow());
            self.app.coming.fails(id, &why);
            self.app.coming.stop(why);
            self.app.coming.rest(PAUSE);
            false
        })
    }

    /// The same, or why it cannot come in now.
    pub(super) fn comes(&self, id: ThreadId, is_asked: bool) -> Result<bool> {
        self.room()?;
        self.bring_in(id, is_asked)
    }

    fn bring_in(&self, id: ThreadId, is_asked: bool) -> Result<bool> {
        let comes = is_asked || !self.app.read(|view| is_deleted(view, id))?;
        if comes { self.arrive(id) } else { self.at_work(id, || self.lay_down(id)) }.map(|()| comes)
    }

    /// Does this with a conversation, unless it is here or somebody is at it. Whoever waits for it is told when it fails.
    fn at_work(&self, id: ThreadId, work: impl FnOnce() -> Result<()>) -> Result<()> {
        if !self.app.coming.begin(id) {
            return Ok(());
        }
        work().inspect_err(|error| self.app.coming.fails(id, &error.problem().message))
    }

    /// What was spent in conversations that are gone, and those that were packed. Whether all of it is here.
    fn others(&self) -> bool {
        let done = self.spent().and_then(|()| self.archive());
        done.inspect_err(|error| log!("import: not all is here, and it tries again in a minute: {error:?}")).is_ok()
    }

    /// Brings in what was said in one conversation, unless it is here or on its way, and has it go on.
    fn arrive(&self, id: ThreadId) -> Result<()> {
        self.at_work(id, || self.arrives(id))
    }

    fn arrives(&self, id: ThreadId) -> Result<()> {
        for helper in self.rows::<ThreadId>(rows::HELPERS, [id])? {
            self.arrive(helper)?;
        }
        let turns = match self.all_turns(id) {
            Ok(turns) => turns,
            Err(error) => self.stays(format!("a turn of {id}"), error.into_anyhow()).map(|()| vec![])?,
        };
        if let Err(error) = self.bring(id, &turns) {
            // Nothing is wrong with it when the core ends: the next one starts it over.
            if self.app.ending.borrow().is_some() {
                return Err(error);
            }
            self.stays(id, error.into_anyhow())?;
            // Without the rest, but not at work for ever.
            self.app.write(|tx| self.came_in(tx, id, &turns))?;
        }
        let is_apart = self.app.read(|view| came(view, id))? == Some(WORDS);
        self.app.coming.arrived(id, is_apart);
        // It may be on the list again since that was written.
        if is_apart && self.app.read(|view| moved(view, id))?.is_some() {
            self.app.coming.wake(id);
        }
        turns::came(self.app, id);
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
        if self.app.read(|view| came(view, id))? != Some(WORDS) {
            let mut allowed = Some(self.talk(id)?.unwrap_or_default());
            let begin = |tx: &mut Tx| {
                // Before its first word, for whoever may find and read them.
                if let Some((config, is_stopped)) = allowed.take()
                    && is_known(tx, id)?
                {
                    talk::take_over(tx, id, config, is_stopped)?;
                }
                messages::remove_former(tx, id)
            };
            self.steps(begin)?;
            self.all_said(id, None, turns)?;
        }
        loop {
            // One that is not on the list goes without the rest until it is.
            let was_listed = self.app.read(|view| is_listed(view, id))?;
            let thread = if was_listed { self.thread(id)? } else { None };
            let beside = thread.map(|thread| self.what_is_beside(&thread)).transpose()?;
            let is_done = self.app.write(|tx| {
                // It may have left the list, or be on it again, while all this was read.
                if is_listed(tx, id)? != was_listed {
                    return Ok(false);
                }
                beside.map_or(Ok(()), |beside| beside.take_over(tx, id))?;
                self.came_in(tx, id, turns).map(|()| true)
            })?;
            if is_done {
                return Ok(());
            }
        }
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

    /// The change that has the last of a conversation. One that is not on the list, or just was not, has nothing to go on
    /// with.
    fn came_in(&self, tx: &mut Tx, id: ThreadId, turns: &[Turn]) -> Result<()> {
        self.turns_in(tx, turns)?;
        messages::came_late(tx, id)?;
        let (here, was_away) = (tx.find::<Thread>(id)?, matches!(came(tx, id)?, Some(ASLEEP | WORDS)));
        let is_away = here.is_none() && is_known(tx, id)?;
        if here.is_some() && was_away {
            // What ends as one leaves the list was yet to come when this one did.
            goals::pause(tx, id)?;
            workflows::stop(tx, id, PUT_AWAY)?;
            council::stop_round(tx, id, PUT_AWAY)?;
            pulls::stop(tx, id)?;
        }
        let thread = here.filter(|_| !was_away);
        let up_to = thread.as_ref().map_or(tx.now, |thread| thread.updated_at);
        tx.put_document(&mark(id), if is_away { &WORDS } else { &up_to })?;
        self.lacks_some(tx)?;
        let is_archived = thread.as_ref().map(|thread| thread.archived);
        if is_archived == Some(true) {
            background::cancel(tx, id, &mut self.running(id)?)?;
        }
        if is_archived.unwrap_or(true) {
            return turns::lost(tx, id, turns::UPDATED, turns::Again::IfAsked);
        }
        titles::consider(tx, id)?;
        let arrival = self.arrival(tx, id)?;
        turns::came_in(tx, id, arrival)?;
        // What it was yet to be told waited for it to be here.
        mochis::of_thread(tx, id)?.map_or(Ok(()), |mochi| mochis::consider(tx, mochi.profile.id))
    }

    /// Between two steps of a conversation: another that somebody waits for goes first. One that nobody waits for lets
    /// all others go first that are not like it. What is wrong with another is not wrong with this one.
    pub(super) fn give_way(&self) -> Result<()> {
        if !self.goes_on() {
            return Ok(());
        }
        let (coming, is_aside) = (&self.app.coming, self.is_aside.replace(false));
        let next = || if is_aside { coming.next(true) } else { coming.wanted().map(|id| (id, true)) };
        while let Some((id, is_asked)) = next() {
            if let Err(error) = self.bring_in(id, is_asked) {
                if self.app.ending.borrow().is_some() {
                    return Err(error);
                }
                log!("import: {id} does not come in now: {:?}", error.into_anyhow());
            }
        }
        self.is_aside.set(is_aside);
        Ok(())
    }
}

fn is_listed(db: &Db, id: ThreadId) -> Result<bool> {
    Ok(db.find::<Thread>(id)?.is_some())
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
        (None, Some((here, deleted))) => (here, deleted <= came || came <= WORDS),
        // It was erased here.
        (None, None) => return Ok(false),
    };
    Ok(is_untouched && (here < there || is_deleted != trash.is_some()))
}
