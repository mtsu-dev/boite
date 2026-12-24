//! Conversations put away: archived, done, or deleted until they are gone for good.
//!
//! A deleted one leaves the `threads` table for `trash`, so nothing else has to know that it exists. What was said in it
//! stays in place until [`tidy`] finds that its time has come: here, or in the journal of the Boite before this one.

use super::{family, left_with, new::created, row, shown};
use crate::{
    agent::{self, door},
    artifacts::previews,
    aside, asks, attachments, browser, checkpoints, contacts, council, desktop,
    error::{Error, Result, refuse},
    goals, import, incognito, letters, messages, mobiles,
    mochis::{self, afar},
    moves, panel_apps, plugins, protected, pulls,
    router::Ctx,
    secrets,
    settings::settings,
    store::{Tx, View},
    team::{self, far},
    terminals, tickets,
    timers::{self, Timer},
    transcripts, turns, usage, windows, workflows, worktrees,
};
use api::{
    DONE, Done, Empty, Json, ThreadId, Time, merge,
    projects::Project,
    threads::{ArchiveParams, ArchiveReason, Removed, Thread, ThreadParams},
    trash::{DeletedThread, DeletionsUpdated},
};
use std::time::Duration;

const DAY: Duration = Duration::from_secs(24 * 60 * 60);

/// Off the list, and out of the way of the machine: whatever works in it stops, and in those it started.
pub fn archive(tx: &mut Tx, asked: ArchiveParams) -> Result<Json<Thread>> {
    let ArchiveParams { thread_id, mut only_if_idle, .. } = asked;
    // A plugin only takes away what is over, and says so on it.
    let by = plugins::actor(tx);
    if by.is_some() {
        let thread = tx.get::<Thread>(thread_id)?;
        if thread.archived {
            return row(tx, &thread);
        }
        if thread.pinned {
            refuse!("{} is pinned, and a plugin archives only unpinned conversations.", thread.title);
        }
        only_if_idle = true;
    }
    let (now, archived) = (tx.now, asked.archived.unwrap_or(true));
    let before = tx.get::<Thread>(thread_id)?;
    let all = if archived { family(tx, thread_id)? } else { left_with(tx, &before)? };
    if only_if_idle {
        all.iter().try_for_each(|id| refuse_at_work(tx, thread_id, &tx.get(*id)?))?;
    }
    if archived {
        moves::refuse_leaving(&before)?;
        moves::drop_wish(tx, thread_id)?;
    } else {
        mochis::bring_back(tx, thread_id)?;
    }
    if archived && before.incognito {
        incognito::refuse_shared(tx, &before, &all)?;
        delete(tx, thread_id)?;
        return row(tx, &Thread { archived, archived_at: Some(now), ..before });
    }
    // All of them before any stops, or one that is left would go on with what became of another.
    for id in &all {
        let was = tx.get::<Thread>(*id)?;
        let thread = tx.edit(*id, |thread: &mut Thread| {
            // One that was away already keeps its dates: nothing new was put away.
            thread.archived_at = archived.then(|| thread.archived_at.unwrap_or(now));
            thread.done_at = (archived && only_if_idle).then(|| thread.done_at.unwrap_or(now));
            if thread.archived && !archived {
                // Whoever brings it back is about to go on with it.
                thread.updated_at = now;
            }
            thread.archived = archived;
            thread.archive_reason = by.clone().map(|by| ArchiveReason::Plugin { archived_at: now, by });
            thread.agent_done_at = None;
            (thread.snoozed_until, thread.pending_move) = (None, None);
        })?;
        if archived && thread.parent_thread_id.is_some() && thread.branch.is_some() {
            worktrees::hasten(tx)?;
        }
        if (was.archived, was.done_at) != (thread.archived, thread.done_at) {
            counted(tx, &thread);
        }
    }
    if archived {
        tickets::forget_under(tx, &before.cwd);
        for id in all {
            team::left(tx, id)?;
            asks::always::forget(tx, id)?;
            far::retire(tx, id)?;
            mochis::put_away(tx, id)?;
            contacts::left(tx, id)?;
            goals::pause(tx, id)?;
            workflows::stop(tx, id, "The thread was archived.")?;
            council::stop_round(tx, id, "The thread that started it was archived.")?;
            turns::stop_all(tx, id)?;
            asks::close_all(tx, id)?;
            turns::review(tx, id);
            close_all(tx, id)?;
        }
    } else {
        if before.archived && before.parent_thread_id.is_some() {
            team::keep(tx, thread_id)?;
        }
        pulls::restored(tx, &before)?;
        turns::read_letters(tx, thread_id)?;
    }
    tidy(tx)?;
    let row = row(tx, &tx.get(thread_id)?)?;
    let unheard = if archived { far::unheard(tx, thread_id, None)? } else { None };
    let Some(stops) = unheard else { return Ok(row) };
    Ok(Json::trusted(merge(row.text(), &format!(r#"{{"pendingRemoteStops":{stops}}}"#))))
}

/// A child is over: it is done, and its agent leaves the machine.
pub fn finish(tx: &mut Tx, child: &Thread) -> Result<()> {
    let (id, now) = (child.id, tx.now);
    let child = tx.edit(id, |child: &mut Thread| {
        (child.archived, child.archived_at, child.done_at) = (true, Some(now), Some(now));
    })?;
    if child.branch.is_some() {
        worktrees::hasten(tx)?;
    }
    counted(tx, &child);
    turns::review(tx, id);
    close_all(tx, id)
}

/// Nothing that still goes on is put away as done, in those a conversation started either.
pub fn refuse_at_work(tx: &Tx, root: ThreadId, thread: &Thread) -> Result<()> {
    let id = thread.id;
    let counts = |sql: &str| Ok::<_, Error>(tx.one::<i64>(sql, [id])?.is_some());
    // Nobody watches a plugin that tidies up, and what a person paused would end with its conversation.
    let is_plugin = plugins::actor(tx).is_some();
    let reason = if !turns::is_free(tx, id)? {
        "a turn is still running"
    } else if thread.background_work.is_some() {
        "background work is still running"
    } else if far::summed(tx, id)?.0.is_some_and(|sum| sum.count > sum.watching || sum.asking > 0) {
        "a subagent on another machine is still running"
    } else if thread.pending_move.is_some() || moves::is_locked(thread) {
        "a move is still in progress"
    } else if letters::waits(tx, id)? {
        "a message is still waiting to be delivered"
    } else if workflows::is_at_work(tx, id)? || is_plugin && workflows::has_open(tx, id)? {
        "a workflow is still running"
    } else if tx.app.asides.lock().contains_key(&id) {
        "a side question is still open"
    } else if is_plugin && tx.app.hub.lock().is_written_in(id) {
        "unsent input is still open on a device"
    } else if counts("SELECT 1 FROM permissions WHERE thread = ?1 UNION ALL SELECT 1 FROM questions WHERE thread = ?1")?
    {
        "a permission or question is still waiting for an answer"
    } else {
        return Ok(());
    };
    let place = if id == root { String::new() } else { format!(" in \"{}\"", thread.title) };
    refuse!(
        {
            "threadId": root,
            "field": "threadId",
            "expected": "an idle conversation family without pending input",
            "activeThreadId": id,
            "reason": reason
        },
        "threadId: {reason}{place}; expected an idle conversation family"
    );
}

/// Closes what a conversation has open beside its turns.
fn close_all(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    aside::put_away(tx, thread)?;
    door::close(tx, thread)?;
    secrets::conversation_over(tx, thread)?;
    terminals::close_all(tx, thread);
    previews::close_all(tx, thread);
    browser::close_all(tx, thread);
    windows::close_all(tx, thread)?;
    mobiles::close_all(tx, thread);
    desktop::close_all(tx, thread)
}

/// Its project says how many of its conversations are put away.
fn counted(tx: &mut Tx, thread: &Thread) {
    if let Some(project) = thread.project_id {
        tx.project_changed(project);
    }
}

/// Hides a conversation and those it started, whose work ends here.
pub async fn remove(ctx: Ctx, asked: ThreadParams) -> Result<Done> {
    incognito::folder_first(ctx, asked.thread_id, |tx| hide(tx, asked)).await
}

/// Puts one away. The folder of an incognito one is gone before anybody hears that it is.
pub async fn put_away(ctx: Ctx, asked: ArchiveParams) -> Result<Json<Thread>> {
    incognito::folder_first(ctx, asked.thread_id, |tx| archive(tx, asked)).await
}

fn hide(tx: &mut Tx, ThreadParams { thread_id }: ThreadParams) -> Result<Done> {
    let thread = tx.get::<Thread>(thread_id)?;
    if thread.parent_thread_id.is_some() {
        refuse!({ "threadId": thread_id }, "This conversation belongs to another one. Delete that one instead.");
    }
    if thread.agent_session_id.is_some() {
        refuse!("A mochi's thread goes when the mochi is archived.");
    }
    moves::refuse_leaving(&thread)?;
    if thread.incognito {
        incognito::refuse_shared(tx, &thread, &family(tx, thread_id)?)?;
    }
    delete(tx, thread_id)?;
    tidy(tx)?;
    Ok(DONE)
}

fn delete(tx: &mut Tx, root: ThreadId) -> Result<()> {
    let now = tx.now;
    let Thread { incognito, cwd, .. } = tx.get(root)?;
    let all = family(tx, root)?.into_iter().map(|id| tx.get::<Thread>(id)).collect::<Result<Vec<_>>>()?;
    for thread in all.iter().filter(|thread| !thread.archived) {
        tx.edit(thread.id, |thread: &mut Thread| thread.archived = true)?;
    }
    if incognito {
        transcripts::gone(tx, &all.iter().map(|thread| thread.id).collect::<Vec<_>>())?;
    }
    for thread in all {
        let (id, archived) = (thread.id, thread.archived);
        // Or it would leave again the moment it comes back.
        let thread =
            Thread { archived, done_at: None, snoozed_until: None, ..leave(tx, &thread, "Conversation deleted")? };
        if incognito {
            erase(tx, id)?;
        } else {
            to_trash(tx, &thread, root, now)?;
        }
        tx.take_change(id);
        counted(tx, &thread);
        removed(tx, id, Some(!incognito))?;
    }
    if incognito {
        tx.then(move |app| incognito::erase(app, cwd));
    } else {
        tx.emit(&DeletionsUpdated {});
        transcripts::deleted(tx)?;
    }
    Ok(())
}

/// Puts a conversation in the trash, with the one it was deleted with.
fn to_trash(tx: &mut Tx, thread: &Thread, root: ThreadId, at: Time) -> Result<()> {
    let sql = "INSERT INTO trash (id, data, root, at) VALUES (?1, ?2, ?3, ?4)";
    tx.execute(sql, (thread.id, serde_json::to_string(thread)?, root, at)).map(drop)
}

/// Ends all that goes on in a conversation whose row is about to leave, and gives what it says by then.
pub(super) fn leave(tx: &mut Tx, thread: &Thread, why: &str) -> Result<Thread> {
    let id = thread.id;
    goals::pause(tx, id)?;
    workflows::stop(tx, id, why)?;
    council::stop_round(tx, id, "The thread that started it was deleted.")?;
    turns::cut(tx, id)?;
    asks::close_all(tx, id)?;
    agent::put_away(tx, id)?;
    close_all(tx, id)?;
    let thread = tx.get(id)?;
    far::removed(tx, id)?;
    contacts::left(tx, id)?;
    Ok(thread)
}

/// Its row is where it can come back from: nobody sees it any more.
pub(super) fn removed(tx: &mut Tx, id: ThreadId, undoable: Option<bool>) -> Result<()> {
    if undoable == Some(true) {
        panel_apps::put_away(tx, id)?;
        mochis::leave_desks(tx, id)?;
    }
    tx.remove::<Thread>(id)?;
    afar::stir(tx, id)?;
    tx.emit(&Removed { thread_id: id, undoable });
    Ok(())
}

/// Puts a conversation of the Boite before this one on the list. It may have been deleted there when it last came.
pub fn take_over(tx: &mut Tx, thread: &Thread) -> Result<()> {
    tx.execute("DELETE FROM trash WHERE id = ?1", [thread.id])?;
    tx.put(thread)
}

/// Puts one in the trash. It may have been on the list when it last came.
pub fn take_over_deleted(tx: &mut Tx, thread: &Thread, root: ThreadId, at: Time) -> Result<()> {
    if tx.find::<Thread>(thread.id)?.is_some() {
        delete(tx, thread.id)?;
    }
    tx.execute("DELETE FROM trash WHERE id = ?1", [thread.id])?;
    to_trash(tx, thread, root, at)
}

/// Every incognito conversation leaves with its core.
pub fn erase_incognito(tx: &mut Tx) -> Result<()> {
    let all = "SELECT id FROM threads WHERE data ->> 'incognito' AND parent IS NULL";
    tx.all(all, [], |row| row.get(0))?.into_iter().try_for_each(|id| delete(tx, id))
}

pub fn deleted(view: &View, _: Empty) -> Result<Json<Vec<DeletedThread>>> {
    let rows = view.all("SELECT data, at FROM trash WHERE id = root ORDER BY at DESC, rowid DESC", [], |row| {
        Ok(merge(&shown(row.get_ref(0)?.as_str()?, None), &format!(r#"{{"deletedAt":{}}}"#, row.get::<_, i64>(1)?)))
    })?;
    Ok(Json::list(rows))
}

pub fn restore(tx: &mut Tx, ThreadParams { thread_id }: ThreadParams) -> Result<Json<Thread>> {
    let rows =
        tx.all("SELECT data FROM trash WHERE root = ?1 ORDER BY rowid", [thread_id], |row| row.get::<_, String>(0))?;
    let threads = rows.iter().map(|row| serde_json::from_str(row)).collect::<serde_json::Result<Vec<Thread>>>()?;
    let Some(root) = threads.first() else { return Err(Error::missing("deleted conversation", thread_id)) };
    if let Some(project) = root.project_id {
        tx.get::<Project>(project)?;
    }
    tx.execute("DELETE FROM trash WHERE root = ?1", [thread_id])?;
    for thread in &threads {
        tx.put(thread)?;
        panel_apps::bring_back(tx, thread.id)?;
        mochis::back_on_desks(tx, thread.id)?;
        counted(tx, thread);
        created(tx, thread)?;
        import::wake(tx, thread.id)?;
    }
    tx.emit(&DeletionsUpdated {});
    row(tx, root)
}

/// Deletes what has been done for long, forgets what was deleted for long, and says when to look again: a minute later
/// for what is held. The settings count in days, and 0 is never. An archived one keeps what its turns changed a week.
/// Once the person chose how old conversations are [kept](transcripts), a deleted one leaves that way.
pub fn tidy(tx: &mut Tx) -> Result<()> {
    let settings = settings(tx)?;
    // Which files of an agent another conversation goes on from is known once all of them are here.
    let keeps = settings.transcript_storage.is_some() || !tx.app.coming.is_empty();
    let forgets = if keeps { 0 } else { settings.thread_deletion_retention_days.0 };
    type Leave = fn(&mut Tx, Vec<ThreadId>) -> Result<()>;
    let kinds: [(u32, &str, Leave); 3] = [
        (
            settings.thread_done_retention_days.0,
            "SELECT id, done AS at FROM threads
              WHERE done > 0 AND parent IS NULL AND data ->> 'agentSessionId' IS NULL",
            |tx, ids| {
                ids.into_iter().try_for_each(|id| {
                    let is_held = agent::held(tx, &tx.get(id)?)?.is_some();
                    if is_held { Ok(()) } else { delete(tx, id) }
                })
            },
        ),
        (forgets, "SELECT id, at FROM trash", |tx, ids| {
            transcripts::gone(tx, &ids)?;
            ids.into_iter().try_for_each(|id| forget(tx, id))
        }),
        (
            7,
            "SELECT id, coalesce(data ->> 'doneAt', data ->> 'archivedAt', data ->> 'updatedAt') AS at FROM threads
              WHERE id IN (SELECT thread FROM checkpoints) AND data ->> 'archived'",
            |tx, ids| ids.into_iter().try_for_each(|id| checkpoints::forget(tx, id)),
        ),
    ];
    let mut next: Option<Time> = None;
    for (days, kind, leave) in kinds.into_iter().filter(|(days, ..)| *days > 0) {
        let before = tx.now - DAY * days;
        let old = tx.all(&format!("SELECT id FROM ({kind}) WHERE at <= ?1"), [before], |row| row.get(0))?;
        leave(tx, old)?;
        let oldest = tx.one::<Option<Time>>(&format!("SELECT min(at) FROM ({kind})"), [])?.flatten();
        next = next.into_iter().chain(oldest.map(|at| (at + DAY * days).max(tx.now + Duration::from_secs(60)))).min();
    }
    next.map_or(Ok(()), |at| timers::set(tx, &Timer::Tidy, at))
}

/// What was said in a conversation, and all else that is known of it.
fn erase(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    super::branch::forget(tx, thread)?;
    far::forget(tx, thread)?;
    checkpoints::forget(tx, thread)?;
    moves::forget(tx, thread)?;
    protected::erase(tx, thread);
    contacts::team_changed(tx, thread)?;
    messages::remove_all(tx, thread)?;
    usage::forget(tx, thread)?;
    attachments::forget_thread(tx, thread)?;
    tx.execute("DELETE FROM drafts WHERE id LIKE '%/' || ?1", [thread])?;
    tx.execute("DELETE FROM private WHERE id LIKE '%/' || ?1", [thread])?;
    tx.execute("DELETE FROM documents WHERE id LIKE '%/' || ?1", [thread])?;
    tx.execute("DELETE FROM workflows WHERE thread = ?1", [thread])?;
    tx.execute("DELETE FROM posts WHERE council IN (SELECT id FROM councils WHERE thread = ?1)", [thread])?;
    tx.execute("DELETE FROM councils WHERE thread = ?1", [thread])?;
    tx.execute("DELETE FROM letters WHERE sender = ?1 OR reader = ?1", [thread]).map(drop)
}

/// For good: what was said in it goes too, and only what it used is remembered.
pub fn forget(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    // Or what a rewind still holds would count nowhere.
    super::branch::forget(tx, thread)?;
    usage::keep(tx, thread, None)?;
    erase(tx, thread)?;
    tx.execute("DELETE FROM trash WHERE id = ?1", [thread])?;
    tx.then(move |app| app.coming.forget(thread));
    tx.emit(&Removed { thread_id: thread, undoable: None });
    tx.emit(&DeletionsUpdated {});
    Ok(())
}
