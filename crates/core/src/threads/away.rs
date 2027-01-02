//! Conversations put away: archived, done, or deleted until they are gone for good.
//!
//! A deleted one leaves the `threads` table for `trash`, so nothing else has to know that it exists. What was said in it
//! stays in place until [its time has come](super::tidy): here, or in the journal of the Boite before this one.

use super::{
    family, left_with,
    new::created,
    row, shown,
    tidy::{self, DAY},
};
use crate::{
    agent::{self, door},
    artifacts::previews,
    aside, asks, attachments, browser, checkpoints, contacts, council, desktop,
    error::{Error, Result, log, refuse},
    goals, import, incognito, letters, messages, mobiles,
    mochis::{self, afar},
    moves, panel_apps, plugins, protected, pulls,
    router::Ctx,
    secrets,
    settings::{settings, storage},
    store::{self, Tx, View},
    team::{self, far},
    terminals, tickets, transcripts, turns, usage, windows, workflows, worktrees,
};
use api::{
    DONE, Done, Empty, Json, ThreadId, Time, merge,
    projects::Project,
    threads::{ArchiveParams, ArchiveReason, Removed, Thread, ThreadParams},
    trash::{DeletedThread, DeletionsUpdated},
};
use serde_json::json;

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
            agent::outdated(tx, id)?;
            turns::stop_all(tx, id)?;
            turns::forget_copy(tx, id, "the conversation was put away");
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
    tidy::watch(tx)?;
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
    turns::forget_copy(tx, id, "its work is done");
    turns::review(tx, id);
    agent::outdated(tx, id)?;
    close_all(tx, id)
}

/// Nothing that still goes on is put away as done, in those a conversation started either.
pub fn refuse_at_work(tx: &Tx, root: ThreadId, thread: &Thread) -> Result<()> {
    let id = thread.id;
    let counts = |sql: &str| Ok::<_, Error>(tx.one::<i64>(sql, [id])?.is_some());
    // Nobody watches a plugin that tidies up, and what a person paused would end with its conversation.
    let is_plugin = plugins::actor(tx).is_some();
    let name = &thread.title;
    let afar = far::summed(tx, id)?.0;
    let (mut said, reason) = if !turns::is_free(tx, id)? {
        (json!({ "says": "work-turn", "name": name }), "a turn is still running")
    } else if thread.background_work.is_some() {
        (json!({ "says": "work-background", "name": name }), "background work is still running")
    } else if afar.as_ref().is_some_and(|sum| sum.count > sum.watching) {
        (json!({ "says": "work-afar", "name": name }), "a subagent on another machine is still running")
    } else if thread.pending_move.is_some() || moves::is_locked(thread) {
        (json!({ "says": "work-move", "name": name }), "a move is still in progress")
    } else if letters::waits(tx, id)? {
        (json!({ "says": "work-letter", "name": name }), "a message is still waiting to be delivered")
    } else if workflows::is_at_work(tx, id)? || is_plugin && workflows::has_open(tx, id)? {
        (json!({ "says": "work-workflow", "name": name }), "a workflow is still running")
    } else if tx.app.asides.lock().contains_key(&id) {
        (json!({ "says": "work-aside", "name": name }), "a side question is still open")
    } else if is_plugin && tx.app.hub.lock().is_written_in(id) {
        (json!({ "says": "work-draft", "name": name }), "unsent input is still open on a device")
    } else if afar.is_some_and(|sum| sum.asking > 0)
        || counts("SELECT 1 FROM permissions WHERE thread = ?1 UNION ALL SELECT 1 FROM questions WHERE thread = ?1")?
    {
        (json!({ "says": "work-asks", "name": name }), "a permission or question is still waiting for an answer")
    } else {
        return Ok(());
    };
    said["threadId"] = json!(root);
    said["field"] = json!("threadId");
    said["expected"] = json!("an idle conversation family without pending input");
    said["activeThreadId"] = json!(id);
    said["reason"] = json!(reason);
    let place = if id == root { String::new() } else { format!(" in \"{name}\"") };
    Err(Error::Because(format!("threadId: {reason}{place}; expected an idle conversation family"), said))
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
        refuse!(
            { "says": "thread-child", "threadId": thread_id },
            "This conversation belongs to another one. Delete that one instead."
        );
    }
    if thread.agent_session_id.is_some() {
        refuse!({ "says": "thread-mochi" }, "A mochi's thread goes when the mochi is archived.");
    }
    moves::refuse_leaving(&thread)?;
    if thread.incognito {
        incognito::refuse_shared(tx, &thread, &family(tx, thread_id)?)?;
    }
    delete(tx, thread_id)?;
    tidy::watch(tx)?;
    Ok(DONE)
}

pub(super) fn delete(tx: &mut Tx, root: ThreadId) -> Result<()> {
    let now = tx.now;
    let Thread { incognito, cwd, .. } = tx.get(root)?;
    let all = family(tx, root)?.into_iter().map(|id| tx.get::<Thread>(id)).collect::<Result<Vec<_>>>()?;
    for thread in all.iter().filter(|thread| !thread.archived) {
        tx.edit(thread.id, |thread: &mut Thread| thread.archived = true)?;
    }
    if incognito {
        transcripts::at_once(tx, all.iter().map(|thread| thread.id).collect())?;
    }
    for thread in all {
        let (id, archived) = (thread.id, thread.archived);
        // Or it would leave again the moment it comes back.
        let thread =
            Thread { archived, done_at: None, snoozed_until: None, ..leave(tx, &thread, "Conversation deleted")? };
        if incognito {
            erase(tx, id)?;
            messages::remove_all(tx, id)?;
            usage::forget(tx, id)?;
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
    let all = "SELECT id FROM threads INDEXED BY threads_unsettled WHERE data ->> 'incognito' AND parent IS NULL";
    tx.all(all, [], |row| row.get(0))?.into_iter().try_for_each(|id| delete(tx, id))
}

pub fn deleted(view: &View, _: Empty) -> Result<Json<Vec<DeletedThread>>> {
    let days = settings(view)?.thread_deletion_retention_days.0;
    let turned = storage::turned(view)?;
    let goes = days > 0 && !view.has_lost();
    let rows = view.all("SELECT data, at FROM trash WHERE id = root ORDER BY at DESC, rowid DESC", [], |row| {
        let at: Time = row.get(1)?;
        let erased = goes.then(|| at.max(turned) + DAY * days);
        let times = json!({ "deletedAt": at, "erasedAt": erased });
        Ok(merge(&shown(row.get_ref(0)?.as_str()?, None), &times.to_string()))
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

/// All that is known of a conversation but what was said in it.
pub(super) fn erase(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    super::branch::forget(tx, thread)?;
    far::forget(tx, thread)?;
    checkpoints::forget(tx, thread)?;
    moves::forget(tx, thread)?;
    protected::erase(tx, thread);
    contacts::team_changed(tx, thread)?;
    attachments::forget_thread(tx, thread)?;
    tx.execute("DELETE FROM drafts WHERE id LIKE '%/' || ?1", [thread])?;
    tx.execute("DELETE FROM private WHERE id LIKE '%/' || ?1", [thread])?;
    tx.execute("DELETE FROM documents WHERE replace(id, rtrim(id, replace(id, '/', '')), '') = ?1", [thread])?;
    tx.then(move |app| {
        if let Err(error) = store::forget_aside(&app.dir, thread) {
            log!("{thread}: what could not be read of it stays: {error}");
        }
    });
    tx.execute("DELETE FROM workflows WHERE thread = ?1", [thread])?;
    tx.execute("DELETE FROM posts WHERE council IN (SELECT id FROM councils WHERE thread = ?1)", [thread])?;
    tx.execute("DELETE FROM councils WHERE thread = ?1", [thread])?;
    tx.execute("DELETE FROM letters WHERE sender = ?1 OR reader = ?1", [thread]).map(drop)
}
