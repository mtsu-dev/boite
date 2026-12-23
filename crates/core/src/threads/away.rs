//! Conversations put away: archived, done, or deleted until they are gone for good.
//!
//! A deleted one leaves the `threads` table for `trash`, so nothing else has to know that it exists. What was said in it
//! stays in place until [`tidy`] finds that its time has come.

use super::{family, new::created, refuse_busy, row, shown};
use crate::{
    artifacts::previews,
    asks, attachments, browser, checkpoints, council, desktop,
    error::{Error, Result, refuse},
    goals, incognito, messages, moves, secrets,
    settings::settings,
    store::{Tx, View},
    team::far,
    terminals,
    timers::{self, Timer},
    transcripts, turns, usage, windows, workflows, worktrees,
};
use api::{
    DONE, Done, Empty, Json, ProjectId, ThreadId, Time, merge,
    projects::Project,
    threads::{ArchiveParams, Removed, Thread, ThreadParams},
    trash::{DeletedThread, DeletionsUpdated},
};
use std::time::Duration;

const DAY: Duration = Duration::from_secs(24 * 60 * 60);

/// Off the list, and out of the way of the machine: whatever works in it stops, and in those it started.
pub fn archive(tx: &mut Tx, asked: ArchiveParams) -> Result<Json<Thread>> {
    let ArchiveParams { thread_id, only_if_idle, .. } = asked;
    let (now, archived) = (tx.now, asked.archived.unwrap_or(true));
    let all = if archived { family(tx, thread_id)? } else { vec![thread_id] };
    if only_if_idle {
        all.iter().try_for_each(|id| refuse_busy(tx, &tx.get(*id)?))?;
    }
    let before = tx.get::<Thread>(thread_id)?;
    if archived {
        moves::refuse_leaving(&before)?;
        moves::drop_wish(tx, thread_id)?;
    }
    if archived && before.incognito {
        delete(tx, thread_id)?;
        return row(tx, &Thread { archived, archived_at: Some(now), ..before });
    }
    // All of them before any stops, or one that is left would go on with what became of another.
    for id in &all {
        let thread = tx.edit(*id, |thread: &mut Thread| {
            // One that was away already keeps its dates: nothing new was put away.
            thread.archived_at = archived.then(|| thread.archived_at.unwrap_or(now));
            thread.done_at = (archived && only_if_idle).then(|| thread.done_at.unwrap_or(now));
            thread.archived = archived;
            thread.agent_done_at = None;
            (thread.snoozed_until, thread.pending_move) = (None, None);
        })?;
        if archived && thread.branch.is_some() {
            timers::set(tx, &Timer::Worktree(*id), now + worktrees::REGRET)?;
        }
        counted(tx, &thread);
    }
    if archived {
        for id in all {
            far::retire(tx, id)?;
            goals::pause(tx, id)?;
            workflows::stop(tx, id, "The thread was archived.")?;
            council::stop_round(tx, id, "The thread that started it was archived.")?;
            turns::stop_all(tx, id)?;
            turns::review(tx, id);
            close_all(tx, id)?;
        }
    } else {
        turns::read_letters(tx, thread_id)?;
    }
    tidy(tx)?;
    let thread = tx.get(thread_id)?;
    row(tx, &thread)
}

/// Closes what a conversation has open beside its turns.
fn close_all(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    secrets::conversation_over(tx, thread)?;
    terminals::close_all(tx, thread);
    previews::close_all(tx, thread);
    browser::close_all(tx, thread);
    windows::close_all(tx, thread)?;
    desktop::close_all(tx, thread)
}

/// Its project says how many of its conversations are put away.
fn counted(tx: &mut Tx, thread: &Thread) {
    if let Some(project) = thread.project_id {
        tx.project_changed(project);
    }
}

/// Hides a conversation and those it started, whose work ends here.
pub fn remove(tx: &mut Tx, ThreadParams { thread_id }: ThreadParams) -> Result<Done> {
    let thread = tx.get::<Thread>(thread_id)?;
    if thread.parent_thread_id.is_some() {
        refuse!("This conversation belongs to another one. Delete that one instead.");
    }
    moves::refuse_leaving(&thread)?;
    delete(tx, thread_id)?;
    tidy(tx)?;
    Ok(DONE)
}

fn delete(tx: &mut Tx, root: ThreadId) -> Result<()> {
    let Thread { incognito, cwd, .. } = tx.get(root)?;
    let all = family(tx, root)?.into_iter().map(|id| tx.get::<Thread>(id)).collect::<Result<Vec<_>>>()?;
    let at = tx.now;
    hide(tx, all, incognito, (&root.to_string(), at))?;
    if incognito {
        tx.then(move |app| incognito::erase(app, cwd));
        return Ok(());
    }
    transcripts::deleted(tx)
}

/// The conversations of a project leave with it, and only it brings them back: none is forgotten in the meantime.
pub fn leave_with(tx: &mut Tx, project: ProjectId) -> Result<()> {
    let of = |tx: &Tx, incognito: bool| {
        tx.rows::<Thread>("WHERE project = ?1 AND coalesce(data ->> 'incognito', 0) = ?2", (project, incognito))
    };
    of(tx, false)?.iter().chain(&of(tx, true)?).try_for_each(moves::refuse_leaving)?;
    for thread in of(tx, true)?.into_iter().filter(|thread| thread.parent_thread_id.is_none()) {
        delete(tx, thread.id)?;
    }
    let all = of(tx, false)?;
    hide(tx, all, false, (&project.to_string(), Time(i64::MAX)))
}

/// They are back, but for those of `open`, which only wait to be opened.
pub fn return_with(tx: &mut Tx, project: ProjectId, open: Vec<ThreadId>) -> Result<()> {
    bring_back(tx, &project.to_string())?;
    for thread_id in open {
        if tx.find::<Thread>(thread_id)?.is_some() {
            archive(tx, ArchiveParams { thread_id, archived: Some(false), only_if_idle: false })?;
        }
    }
    Ok(())
}

/// Takes conversations off every list, their work ended. They wait in the trash under `root`, or are erased.
fn hide(tx: &mut Tx, all: Vec<Thread>, erased: bool, (root, at): (&str, Time)) -> Result<()> {
    for thread in &all {
        tx.edit(thread.id, |thread: &mut Thread| thread.archived = true)?;
    }
    for Thread { id, archived, .. } in all {
        goals::pause(tx, id)?;
        workflows::stop(tx, id, "Conversation deleted")?;
        council::stop_round(tx, id, "The thread that started it was deleted.")?;
        turns::cut(tx, id)?;
        asks::close_all(tx, id)?;
        close_all(tx, id)?;
        // Or it would leave again the moment it comes back.
        let thread = Thread { archived, done_at: None, snoozed_until: None, ..tx.get(id)? };
        far::removed(tx, id)?;
        if erased {
            erase(tx, id)?;
        } else {
            let sql = "INSERT INTO trash (id, data, root, at) VALUES (?1, ?2, ?3, ?4)";
            tx.execute(sql, (id, serde_json::to_string(&thread)?, root, at))?;
        }
        tx.remove::<Thread>(id)?;
        tx.then(move |app| drop(app.asides.lock().remove(&id)));
        counted(tx, &thread);
        tx.emit(&Removed { thread_id: id, undoable: Some(!erased) });
    }
    if !erased {
        tx.emit(&DeletionsUpdated {});
    }
    Ok(())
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
    let threads = bring_back(tx, &thread_id.to_string())?;
    let Some(root) = threads.first() else { return Err(Error::missing("deleted conversation", thread_id)) };
    if let Some(project) = root.project_id {
        tx.get::<Project>(project)?;
    }
    row(tx, root)
}

/// Those that wait in the trash under that root, back on the list.
fn bring_back(tx: &mut Tx, root: &str) -> Result<Vec<Thread>> {
    let rows =
        tx.all("SELECT data FROM trash WHERE root = ?1 ORDER BY rowid", [root], |row| row.get::<_, String>(0))?;
    let threads = rows.iter().map(|row| serde_json::from_str(row)).collect::<serde_json::Result<Vec<Thread>>>()?;
    if tx.execute("DELETE FROM trash WHERE root = ?1", [root])? == 0 {
        return Ok(threads);
    }
    for thread in &threads {
        tx.put(thread)?;
        counted(tx, thread);
        created(tx, thread)?;
    }
    tx.emit(&DeletionsUpdated {});
    Ok(threads)
}

/// Deletes what has been done for long, forgets what has been deleted for long, and says when to look again. The
/// settings count these in days, and 0 is never. Once the person chose how old conversations are [kept](transcripts), a
/// deleted one leaves that way.
pub fn tidy(tx: &mut Tx) -> Result<()> {
    let settings = settings(tx)?;
    let is_packed = settings.transcript_storage.is_some();
    let forgets = if is_packed { 0 } else { settings.thread_deletion_retention_days.0 };
    type Leave = fn(&mut Tx, ThreadId) -> Result<()>;
    let kinds: [(u32, &str, Leave); 2] = [
        (
            settings.thread_done_retention_days.0,
            "SELECT id, done AS at FROM threads WHERE done > 0 AND parent IS NULL",
            delete,
        ),
        (forgets, "SELECT id, at FROM trash WHERE root GLOB 'thr_*'", forget),
    ];
    let mut next: Option<Time> = None;
    for (days, kind, leave) in kinds.into_iter().filter(|(days, ..)| *days > 0) {
        let before = tx.now - DAY * days;
        for id in tx.all(&format!("SELECT id FROM ({kind}) WHERE at <= ?1"), [before], |row| row.get(0))? {
            leave(tx, id)?;
        }
        let oldest = tx.one::<Option<Time>>(&format!("SELECT min(at) FROM ({kind})"), [])?.flatten();
        next = next.into_iter().chain(oldest.map(|at| at + DAY * days)).min();
    }
    next.map_or(Ok(()), |at| timers::set(tx, &Timer::Tidy, at))
}

/// What was said in a conversation, and all else that is known of it.
fn erase(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    super::branch::forget(tx, thread)?;
    far::forget(tx, thread)?;
    checkpoints::forget(tx, thread)?;
    moves::forget(tx, thread)?;
    messages::remove_all(tx, thread)?;
    attachments::forget_thread(tx, thread)?;
    tx.execute("DELETE FROM drafts WHERE id LIKE '%/' || ?1", [thread])?;
    tx.execute("DELETE FROM documents WHERE id LIKE '%/' || ?1", [thread])?;
    tx.execute("DELETE FROM workflows WHERE thread = ?1", [thread])?;
    tx.execute("DELETE FROM posts WHERE council IN (SELECT id FROM councils WHERE thread = ?1)", [thread])?;
    tx.execute("DELETE FROM councils WHERE thread = ?1", [thread])?;
    tx.execute("DELETE FROM letters WHERE sender = ?1 OR reader = ?1", [thread]).map(drop)
}

/// For good: what was said in it goes too, and only what it used is remembered.
pub fn forget(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    usage::keep(tx, thread)?;
    erase(tx, thread)?;
    tx.execute("DELETE FROM trash WHERE id = ?1", [thread])?;
    tx.emit(&Removed { thread_id: thread, undoable: None });
    tx.emit(&DeletionsUpdated {});
    Ok(())
}
