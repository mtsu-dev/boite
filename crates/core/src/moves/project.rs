//! Conversations that go on in another project of this machine, with those they started.
//!
//! The wish stands on the row of the conversation, for a person to see and take back. It is done when the turn is over
//! and before another begins, however often the core stops: making a worktree takes a while, and until then
//! [nothing begins](super::is_held).

use super::refuse_locked;
use crate::{
    App, Caller,
    error::{Error, Result, log, refuse},
    goals,
    projects::{self, folder_of},
    router::{Ctx, Routes},
    store::{Db, Document, Tx},
    threads, turns,
    worktrees::{self, Made, New},
};
use agents::Protocol;
use api::{
    Json, ThreadId,
    messages::{Part, Text},
    moves::{
        AgentMove, AgentMoveParams, AgentMoved, By, End, MachineMove, Move, MoveCancel, MoveParams, Notice,
        PendingMove, When,
    },
    projects::Project,
    threads::{Thread, ThreadParams},
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::path::Path;

pub fn routes(routes: &mut Routes) {
    routes.call::<Move, _>(to_project);
    routes.write::<MoveCancel>(|tx, ThreadParams { thread_id }| {
        if tx.get::<Thread>(thread_id)?.pending_move.is_none() {
            refuse!(
                { "says": "move-none", "threadId": thread_id, "field": "threadId", "expected": "a thread with a pending move" },
                "thread {thread_id} has no move waiting for its turn to end"
            );
        }
        if !turns::has_running(tx, thread_id)? {
            refuse!({ "says": "moving" }, "This conversation is moving now.");
        }
        threads::edit(tx, thread_id, |thread| thread.pending_move = None)
    });
    routes.call::<AgentMove, _>(by_agent);
}

/// To another project, now or once its turn is over.
pub async fn to_project(ctx: Ctx, asked: MoveParams) -> Result<Json<Thread>> {
    let MoveParams { thread_id: id, project_id, stop_background } = asked;
    let waits = ctx.app.write_for(ctx.caller, Some(ctx.client), |tx| {
        let target = tx.get::<Project>(project_id)?;
        wish(tx, id, &target, By::User, stop_background)
    })?;
    if waits { ctx.app.write(|tx| threads::edit(tx, id, |_| {})) } else { go(ctx, id).await }
}

async fn by_agent(ctx: Ctx, asked: AgentMoveParams) -> Result<AgentMoved> {
    let id = asked.thread_id;
    let (target, waits, stops, plain) = ctx.app.write_for(ctx.caller, Some(ctx.client), |tx| {
        let target = named(tx, &asked.project)?;
        let family = threads::family(tx, id)?.into_iter().map(|id| tx.get::<Thread>(id)).collect::<Result<Vec<_>>>()?;
        let stops = family.iter().any(|thread| thread.background_work.is_some());
        let plain = target.kind.is_none() && !has_own(&tx.get(id)?, &target);
        Ok((target.clone(), wish(tx, id, &target, By::Agent, Some(true))?, stops, plain))
    })?;
    let cwd = if waits { plain.then(|| target.path.clone()) } else { Some(go(ctx, id).await?.read()?.cwd) };
    Ok(AgentMoved {
        thread_id: id,
        project_id: target.id,
        project: target.name,
        project_path: target.path,
        cwd,
        when: if waits { When::TurnEnd } else { When::Done },
        stops_background: stops,
    })
}

/// A project as an agent names it: its id, its folder, or its name if there is one of that name.
fn named(db: &Db, typed: &str) -> Result<Project> {
    let (typed, all) = (typed.trim(), db.rows::<Project>("ORDER BY rowid", [])?);
    let exact = all.iter().find(|it| it.id.to_string() == typed);
    let exact = exact.or_else(|| all.iter().find(|it| Path::new(&it.path) == Path::new(typed)));
    let same: Vec<_> = all.iter().filter(|it| it.name.to_lowercase() == typed.to_lowercase()).collect();
    match (exact, &same[..]) {
        (Some(found), _) => Ok(found.clone()),
        (None, [found]) => Ok((*found).clone()),
        (None, []) => {
            let expected = "the id, name or absolute folder of a project added to Boite";
            Err(Error::Gone(
                format!("no project {typed} in Boite; boite projects lists them"),
                json!({ "field": "project", "expected": expected }),
            ))
        }
        (None, _) => refuse!(
            { "field": "project", "expected": "one project" },
            "{} projects are named {typed}; name one by its id or folder", same.len()
        ),
    }
}

/// Writes down that a conversation goes to a project. Whether it waits for the end of a turn; if not, it [goes](go).
/// `stops` says whether what its agents left running ends with that, or goes on in the old folder.
fn wish(tx: &mut Tx, id: ThreadId, target: &Project, by: By, stops: Option<bool>) -> Result<bool> {
    let thread = tx.get::<Thread>(id)?;
    check(tx, &thread, target)?;
    if !Path::new(&target.path).is_dir() {
        refuse!(
            { "projectId": target.id, "path": target.path, "field": "projectId", "expected": "a project whose folder exists" },
            "the folder {} of project {} does not exist", target.path, target.name
        );
    }
    for id in threads::family(tx, id)?.into_iter().filter(|_| stops.is_none()) {
        if tx.get::<Thread>(id)?.background_work.is_some() {
            let expected = format!("true to stop it, or false to leave it running in {}", thread.cwd);
            refuse!(
                { "says": "move-background", "threadId": id, "field": "stopBackground", "expected": expected },
                "the agent still runs work in the background in {}; say whether to stop it", thread.cwd
            );
        }
    }
    let waits = turns::has_running(tx, id)?;
    if !waits && thread.pending_move.is_some() {
        refuse!({ "says": "moving" }, "This conversation is moving now.");
    }
    let wish = PendingMove { project_id: target.id, project: target.name.clone(), by, at: tx.now };
    tx.edit(id, |thread: &mut Thread| thread.pending_move = Some(wish))?;
    Stops(stops == Some(true)).put(tx, id)?;
    Ok(waits)
}

/// Whether the move of a conversation ends what its agents left running.
#[derive(Default, Serialize, Deserialize)]
struct Stops(bool);

impl Document for Stops {
    const NAME: &'static str = "move.stops";
    type Id = ThreadId;
}

/// Refuses what cannot go to a project, whenever that is asked.
fn check(db: &Db, thread: &Thread, target: &Project) -> Result<()> {
    let about = |expected| json!({ "threadId": thread.id, "field": "threadId", "expected": expected });
    let because = |expected, why: &str| Err(Error::Because(why.into(), about(expected)));
    refuse_locked(thread)?;
    if matches!(thread.machine_move, Some(MachineMove::Waiting { .. })) {
        refuse!("Cancel the move to another machine before moving this thread to another project");
    }
    if thread.agent_session_id.is_some() || thread.project_id.is_none() || thread.council_id.is_some() {
        return because("a conversation thread", "a mochi's thread stays its own and cannot move to a project");
    }
    if let Some(parent) = thread.parent_thread_id {
        let mut about = about("a thread that is not a sub-thread");
        about["parentThreadId"] = json!(parent);
        let why = "a sub-thread moves with its parent; move the parent thread instead";
        return Err(Error::Because(why.into(), about));
    }
    if thread.archived {
        return because("a thread that is not archived", "cannot move an archived thread");
    }
    if thread.incognito {
        let why = "an incognito conversation cannot be moved: it is erased when it is left";
        return because("a conversation that is not incognito", why);
    }
    if thread.project_id == Some(target.id) {
        refuse!(
            { "threadId": thread.id, "projectId": target.id, "field": "projectId", "expected": "another project than its own" },
            "thread {} is already in project {}", thread.id, target.name
        );
    }
    for child in threads::family(db, thread.id)?.into_iter().filter(|child| *child != thread.id) {
        if threads::is_busy(db, child)? {
            refuse!(
                { "threadId": thread.id, "busyThreadId": child, "reason": "turn-in-flight", "expected": "an idle thread" },
                "sub-thread {child} has a turn running or queued; stop it before moving the thread"
            );
        }
    }
    Ok(())
}

/// A turn is over, or the core starts: a conversation goes where it was to go.
pub fn rested(tx: &mut Tx, thread: &Thread) -> Result<bool> {
    let goes = thread.pending_move.is_some() && !turns::has_running(tx, thread.id)?;
    let id = thread.id;
    if goes {
        tx.then(move |app| drop(host::task::spawn(go_late(app, id))));
    }
    Ok(goes)
}

/// Nobody waits for the answer, so the conversation has it.
async fn go_late(app: &'static App, id: ThreadId) {
    let Ok(Some(wish)) = app.read(|view| Ok(view.find::<Thread>(id)?.and_then(|thread| thread.pending_move))) else {
        return;
    };
    let ctx = Ctx { app, caller: Caller::Core, client: 0 };
    if let Err(error) = go(ctx, id).await {
        let who = if wish.by == By::Agent { "the agent" } else { "the user" };
        let why = error.problem().message;
        let line = format!("The move to project {} {who} asked for did not happen: {why}", wish.project);
        let told = app.write(|tx| turns::note(tx, id, line.into()));
        told.unwrap_or_else(|error| log!("{id}: {error:?}"));
    }
}

/// Does what is on the row of a conversation, then lets it go on.
async fn go(ctx: Ctx, id: ThreadId) -> Result<Json<Thread>> {
    let gone = change(ctx, id).await;
    ctx.app.write(|tx| {
        if tx.find::<Thread>(id)?.is_none() {
            return Ok(());
        }
        tx.edit(id, |thread: &mut Thread| thread.pending_move = None)?;
        Stops::forget(tx, id)?;
        goals::look(tx, id)?;
        turns::pump(tx, id)?;
        turns::read_letters(tx, id)
    })?;
    gone?;
    ctx.app.write(|tx| threads::edit(tx, id, |_| {}))
}

async fn change(ctx: Ctx, id: ThreadId) -> Result<()> {
    let found = ctx.app.read(|view| {
        let thread = view.get::<Thread>(id)?;
        let Some(wish) = thread.pending_move.clone() else {
            refuse!({ "says": "move-back" }, "This move was taken back.")
        };
        let target = view.get::<Project>(wish.project_id)?;
        check(view, &thread, &target)?;
        Ok((thread, wish, target))
    });
    let (thread, wish, target) = found?;
    let go_to = |tx: &mut Tx, cwd: &str, own: Option<&Made>| {
        let now = tx.get::<Thread>(id)?;
        check(tx, &now, &target)?;
        if (now.project_id, &now.cwd) != (thread.project_id, &thread.cwd) {
            refuse!("thread {id} moved to {} meanwhile", now.cwd);
        }
        write(tx, &now, wish.by, &target, cwd, own)
    };
    if has_own(&thread, &target) {
        return worktrees::add(ctx, &target, New::default(), |tx, made| go_to(tx, &made.path, Some(made))).await;
    }
    let cwd = folder_of(&target, &thread.title)?;
    ctx.app.write_for(ctx.caller, Some(ctx.client), |tx| go_to(tx, &cwd, None))
}

/// Whether a conversation that has a worktree gets another one.
fn has_own(thread: &Thread, target: &Project) -> bool {
    thread.branch.is_some() && target.kind.is_none() && Path::new(&target.path).join(".git").exists()
}

/// The conversation and those it started are there from now on. What they left in the old folder stays in it.
fn write(tx: &mut Tx, root: &Thread, by: By, target: &Project, cwd: &str, own: Option<&Made>) -> Result<()> {
    let source = projects::of(tx, root)?;
    let end = |project: &Project, cwd: &str| End {
        project_id: project.id.to_string(),
        name: project.name.clone(),
        cwd: cwd.into(),
    };
    let from = source.as_ref().map(|source| end(source, &root.cwd)).unwrap_or_else(|| end(target, &root.cwd));
    let (to, branch) = (end(target, cwd), own.map(|made| &*made.branch));
    let (now, stops) = (tx.now, Stops::of(tx, root.id)?.0);
    for id in threads::family(tx, root.id)? {
        if stops {
            turns::stop_background(tx, id)?;
        }
        let thread = tx.get::<Thread>(id)?;
        // It goes on with its session wherever it is started. The others find theirs by the folder they ran in.
        let keeps = tx.app.providers.get(&thread.provider_id).is_ok_and(|it| it.protocol == Some(Protocol::Codex));
        let first = thread
            .move_note
            .as_ref()
            .map_or_else(|| End { cwd: thread.cwd.clone(), ..from.clone() }, |it| it.from.clone());
        let note = told(&first, &to, branch);
        let notice = Notice { from: first, to: to.clone(), note, at: now, by: None };
        tx.edit(id, |thread: &mut Thread| {
            thread.project_id = Some(target.id);
            thread.cwd = cwd.into();
            thread.branch = own.map(|made| made.branch.clone());
            thread.branch_naming_pending = own.is_some();
            thread.worktree_start = own.map(|made| made.start.clone());
            (thread.folder_gone, thread.worktree_removed, thread.pending_move) = (None, None, None);
            // The agent that asked knows it. One that is back where it was has nothing to hear.
            thread.move_note = Some(notice).filter(|it| by == By::User && it.from.cwd != it.to.cwd);
            if keeps {
                thread.session_generation += 1;
            } else {
                turns::forget_session(thread);
            }
        })?;
        turns::review(tx, id);
    }
    if by == By::Agent {
        let note = format!("You moved this thread from project {} ({}) to {}", from.name, from.cwd, place(&to, branch));
        let notice = Notice { from, to, note, at: now, by: Some(By::Agent) };
        let more = [(super::MOVED.to_string(), json!(notice))].into_iter().collect();
        turns::note(tx, root.id, Part::Text(Text { more, ..Text::default() }))?;
    }
    for project in root.project_id.into_iter().chain([target.id]) {
        tx.project_changed(project);
    }
    if target.archived == Some(true) {
        projects::edit(tx, target.id, |project| project.archived = None)?;
    }
    Ok(())
}

/// The same for one that a person puts elsewhere at once, because its folder is gone.
pub fn relocate(tx: &mut Tx, thread: &Thread, project: &Project, cwd: &str, own: Option<&Made>) -> Result<()> {
    if thread.project_id != Some(project.id) {
        check(tx, thread, project)?;
    }
    // What still runs works in a folder that is not there.
    Stops(true).put(tx, thread.id)?;
    write(tx, thread, By::User, project, cwd, own)?;
    Stops::forget(tx, thread.id)
}

/// The first word of a move that a conversation has from the message at `seq` on, or that waits to be said.
pub fn since(db: &Db, thread: &Thread, seq: i64) -> Result<Option<Notice>> {
    let said = "SELECT head ->> 'moved' FROM messages JOIN parts ON message = messages.seq AND idx = 0
                WHERE thread = ?1 AND messages.seq >= ?2 AND head ->> 'moved' IS NOT NULL ORDER BY messages.seq LIMIT 1";
    let said = db.one::<String>(said, (thread.id, seq))?;
    Ok(said.map(|said| serde_json::from_str(&said)).transpose()?.or_else(|| thread.move_note.clone()))
}

/// The messages from `seq` on are taken out. Where one of them said that the conversation moved, the next one says it
/// again, from where it was before all of them.
pub fn unsay(tx: &mut Tx, thread: &Thread, seq: i64) -> Result<()> {
    let Some(first) = since(tx, thread, seq)? else { return Ok(()) };
    let project = projects::of(tx, thread)?;
    let notice = if first.from.cwd == thread.cwd {
        None
    } else if first.by.is_none() && first.to.cwd == thread.cwd {
        Some(first)
    } else {
        let to = End {
            project_id: project.as_ref().map(|project| project.id.to_string()).unwrap_or_default(),
            name: project.map(|project| project.name).unwrap_or_default(),
            cwd: thread.cwd.clone(),
        };
        let note = told(&first.from, &to, thread.branch.as_deref());
        Some(Notice { from: first.from, to, note, at: tx.now, by: None })
    };
    tx.edit(thread.id, |thread: &mut Thread| thread.move_note = notice).map(drop)
}

fn place(to: &End, branch: Option<&str>) -> String {
    let own = branch.map(|branch| format!(" (a new git worktree on branch {branch})")).unwrap_or_default();
    format!("project {} ({}). Your working directory is now {}{own}.", to.name, to.cwd, to.cwd)
}

/// What the agent reads before its next prompt.
fn told(from: &End, to: &End, branch: Option<&str>) -> String {
    format!(
        "This thread moved from project {} ({}) to {}\n\
         - Run every command and resolve every relative path from this new directory.\n\
         - File contents, paths, git state and command results from earlier in this conversation describe the old \
         folder: read files again here before relying on them.\n\
         - Changes made in the old folder stayed there and were not carried over. Leave the old folder alone unless \
         the user asks.\n\
         - Follow this project's own instructions (CLAUDE.md, AGENTS.md or the like), not the old project's.\n\n",
        from.name,
        from.cwd,
        place(to, branch)
    )
}
