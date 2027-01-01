//! A conversation on its way out: where it can go, and all that is sent of it.

use super::{
    DOOR_CLOSED, Move,
    offer::{self, Agent, Answer, Asked, History, Identity, Match, Offer, Said},
    put, refuse_locked, rested,
    state::{Event, State, target},
    work,
};
use crate::{
    App, agent, drafts,
    error::{Error, Result, refuse},
    group::{self, Member, ask},
    messages, mochis, origin,
    router::Ctx,
    store::{Db, Tx},
    team, threads, worktrees,
};
use api::{
    DONE, Done, Json, ThreadId,
    moves::{Link, ProposeParams, Target, ToMachineParams},
    projects::{Project, ProjectKind},
    threads::{PermissionMode, Thread, ThreadParams},
};
use base64::prelude::{BASE64_STANDARD, Engine};
use futures_util::future::join_all;
use std::{path::Path, time::Duration};
use tokio::time::timeout;

/// How long to answer somebody who looks on.
const SOON: Duration = Duration::from_secs(8);
/// How long somebody waits to see a conversation leave: less than an app gives a method.
const REPLY: Duration = Duration::from_secs(90);

/// A conversation that can go, and its project.
fn source(db: &Db, thread: ThreadId) -> Result<(Thread, Project)> {
    let thread = db.get::<Thread>(thread)?;
    if thread.pending_move.is_some() {
        refuse!("Cancel the move to another project before moving this thread to another machine");
    }
    let is_own = thread.agent_session_id.is_none() && !team::is_child(db, &thread)? && thread.council_id.is_none();
    let Some(project) = thread.project_id.filter(|_| is_own && !thread.archived && !thread.incognito) else {
        refuse!("Only an active project conversation can move between machines");
    };
    let project = db.get::<Project>(project)?;
    if project.kind == Some(ProjectKind::Drafts) {
        refuse!("This conversation has no available project to move");
    }
    Ok((thread, project))
}

/// Refuses to go while something would be left behind.
pub fn settled(db: &Tx, thread: ThreadId) -> Result<()> {
    if drafts::waits(db, thread)? {
        refuse!("Send or clear the queued messages before moving this thread");
    }
    // The card of a mochi waits for as long as its person likes. It stays behind.
    let is_mochi = mochis::of_thread(db, thread)?.is_some();
    let goes_on = if is_mochi { agent::works_on } else { agent::goes_on };
    for id in threads::family(db, thread)? {
        if db.one::<i64>("SELECT 1 FROM terminals WHERE thread = ?1", [id])?.is_some() {
            refuse!("Close the open terminals before moving this thread");
        }
        let runs = "SELECT 1 FROM workflows WHERE thread = ?1 AND state IN ('running', 'paused')";
        // What a subagent elsewhere finds comes back here.
        let is_away = if is_mochi {
            team::far::at_work(db, id)?.is_some()
        } else {
            team::far::summed(db, id)?.0.is_some_and(|sum| sum.count > sum.watching || sum.asking > 0)
        };
        if goes_on(db, &db.get(id)?)?.is_some() || is_away || db.one::<i64>(runs, [id])?.is_some() {
            refuse!("Stop the background work, subagents or other move before moving this thread");
        }
    }
    Ok(())
}

/// Answers once it left, or did not. One that waits for its turn to end is told at once.
pub async fn to_machine(ctx: Ctx, asked: ToMachineParams) -> Result<Json<Thread>> {
    let (app, id) = (ctx.app, asked.thread_id);
    app.write_for(ctx.caller, Some(ctx.client), |tx| choose(tx, asked))?;
    let is_over = || {
        let now = app.read(|view| view.get::<Thread>(id))?.machine_move;
        let goes = matches!(&now, Some(State::Moving { .. }))
            || matches!(&now, Some(State::Confirming { reason, .. }) if reason.is_empty());
        Ok(((), !goes))
    };
    app.stirred.watch(REPLY, is_over).await?;
    app.read(|view| threads::one(view, id))
}

fn choose(tx: &mut Tx, asked: ToMachineParams) -> Result<()> {
    let ToMachineParams { thread_id: id, core_id, project_id } = asked;
    let machine = group::member(tx, &core_id)?.card.name;
    if core_id == tx.app.keys.id || project_id.is_empty() || project_id.len() > 160 {
        refuse!("coreId: pick another machine of this group, and a project there");
    }
    let to = Target { core_id, machine, project_id, project: String::new() };
    let is_same = |other: &Target| (&other.core_id, &other.project_id) == (&to.core_id, &to.project_id);
    if let Some(before) = tx.find::<Move>(id)?
        && let State::Confirming { target, .. } = &before.state
        && is_same(target)
    {
        let state = State::Confirming { target: target.clone(), reason: String::new() };
        put(tx, &Move { state, ..before })?;
        return group::call(tx, &to.core_id);
    }
    let (thread, _) = source(tx, id)?;
    refuse_locked(&thread)?;
    if drafts::waits(tx, id)? {
        refuse!("Send or clear the queued messages before moving this thread");
    }
    let state = State::Waiting { target: to };
    put(tx, &Move { thread: id, request: String::new(), state, mochi: None, at: tx.now, again: None })?;
    rested(tx, id)
}

pub fn propose(tx: &mut Tx, ProposeParams { thread_id: id, reason }: ProposeParams) -> Result<Done> {
    let reason = reason.trim().to_string();
    if reason.is_empty() || offer::length(&reason) > 500 {
        return Err(Error::Invalid("reason: expected 1 to 500 characters".into()));
    }
    let (thread, _) = source(tx, id)?;
    refuse_locked(&thread)?;
    if matches!(thread.machine_move, Some(State::Waiting { .. })) {
        refuse!("The owner already chose a destination");
    }
    let state = State::Proposed { reason };
    put(tx, &Move { thread: id, request: String::new(), state, mochi: None, at: tx.now, again: None })?;
    Ok(DONE)
}

/// Tells a machine to forget what it was sent. It does so by itself in the end.
pub async fn discard(app: &'static App, core: String, request: String) {
    let member = app.read(|view| group::member(view, &core));
    if let Ok(member) = member {
        let _ = ask(app, &member, &Asked::Discard { id: request }).await;
    }
}

/// The machines that answer soon, and have the project of a conversation.
pub async fn machines(Ctx { app, .. }: Ctx, ThreadParams { thread_id }: ThreadParams) -> Result<Vec<Target>> {
    let (project, others) = app.read(|view| Ok((source(view, thread_id)?.1, group::others(view, app)?)))?;
    if others.is_empty() {
        return Ok(vec![]);
    }
    let (identity, _) = work::identity(project.path.as_ref()).await?;
    let found = others.iter().map(|member| async {
        let asked = Asked::Find { identity: identity.clone(), candidates: vec![] };
        let found = timeout(SOON, find(app, member, &asked)).await.ok()?.ok()?;
        let (core_id, machine) = (&member.card.core_id, &member.card.name);
        let target = |Match { project_id, project, .. }| Target {
            core_id: core_id.clone(),
            machine: machine.clone(),
            project_id,
            project,
        };
        Some(found.into_iter().map(target).collect::<Vec<_>>())
    });
    Ok(join_all(found).await.into_iter().flatten().flatten().collect())
}

async fn ask(app: &'static App, member: &Member, asked: &Asked) -> Result<Answer> {
    ask::ask_within::<ask::MoveThread>(app, member, asked, super::WORK).await.map_err(|error| match error {
        Error::Refused(why) if why == DOOR_CLOSED => Error::Refused(format!(
            "{} does not let the other machines of its group send it conversations: that is a switch in its settings",
            member.card.name
        )),
        error => error,
    })
}

async fn find(app: &'static App, member: &Member, asked: &Asked) -> Result<Vec<Match>> {
    match ask(app, member, asked).await? {
        Answer::Found(found) => Ok(found),
        _ => refuse!("The destination returned an unreadable project list"),
    }
}

/// Sends all of a conversation, which the other machine makes ready and shows to nobody.
pub async fn hand_over(app: &'static App, id: ThreadId, request: &str, to: &Target, folder: &Path) -> Result<()> {
    let (thread, project, member) = app.write(|tx| {
        settled(tx, id)?;
        let (thread, project) = source(tx, id)?;
        Ok((thread, project, group::member(tx, &to.core_id)?))
    })?;
    let (identity, head) = work::identity(project.path.as_ref()).await?;
    let cwd = head.is_some().then(|| Path::new(&thread.cwd));
    let there = over_there(app, &member, &project, &identity, cwd, &to.project_id).await?;
    app.write(|tx| {
        let target = Target { project: there.project.clone(), ..to.clone() };
        let now = Move { state: State::Moving { target }, ..tx.get(id)? };
        put(tx, &now)
    })?;
    let workspace = match cwd {
        Some(cwd) => {
            // A branch that takes its name has none for a moment.
            let alone = worktrees::gate(app, &project.path).await;
            let (work, data) = work::pack(project.path.as_ref(), cwd, &there, folder).await?;
            drop(alone);
            for (index, piece) in data.chunks(offer::PIECE).enumerate() {
                let data = BASE64_STANDARD.encode(piece);
                ask(app, &member, &Asked::Chunk { id: request.into(), index, data }).await?;
            }
            Some(work)
        }
        None => None,
    };
    let from = Link {
        thread_id: id.to_string(),
        title: thread.title,
        project_id: project.id.to_string(),
        project: project.name,
        machine: None,
    };
    let Thread { provider_id, model, effort, speed, .. } = thread;
    let agent = Agent { provider_id, model, effort, speed, permission_mode: PermissionMode::Default };
    let history = app.read(|view| history(view, id))?;
    let (id, project_id) = (request.into(), to.project_id.clone());
    let offer = Offer { id, project_id, identity, from, agent, workspace, history };
    match ask(app, &member, &Asked::Prepare(Box::new(offer))).await? {
        Answer::Thread { thread } if thread.project_id == to.project_id => Ok(()),
        Answer::Refused { refused } => Err(Error::Refused(refused)),
        _ => refuse!("The destination did not prepare a thread"),
    }
}

/// Asks a machine to show what it made ready, and what became of that.
pub async fn publish(app: &'static App, now: &Move, member: &Member) -> Result<Event> {
    let project = target(&now.state).map(|to| &to.project_id);
    Ok(match ask(app, member, &Asked::Activate { id: now.request.clone() }).await? {
        Answer::Thread { thread } if project == Some(&thread.project_id) => {
            Event::Published(Link { machine: Some(member.card.name.clone()), ..thread })
        }
        Answer::Refused { refused } => Event::Refused(refused),
        _ => Event::Silent("The destination has not confirmed the move yet".into()),
    })
}

/// The project of a conversation as another machine has it, with a commit under `cwd` that both have if there is one.
async fn over_there(
    app: &'static App,
    member: &Member,
    project: &Project,
    identity: &Identity,
    cwd: Option<&Path>,
    id: &str,
) -> Result<Match> {
    let candidates = match cwd {
        Some(cwd) => {
            let _alone = worktrees::gate(app, &project.path).await;
            work::candidates(cwd).await?
        }
        None => vec![],
    };
    let asked = Asked::Find { identity: identity.clone(), candidates: candidates.clone() };
    let found = find(app, member, &asked).await?.into_iter().find(|it| it.project_id == id);
    let Some(found) = found else { refuse!("The destination no longer has a matching project") };
    // Only a commit that was named can be left out.
    let base = found.base.filter(|base| candidates.contains(base));
    Ok(Match { base, ..found })
}

/// As much of the end of a conversation as goes along, as text.
pub fn history(db: &Db, thread: ThreadId) -> Result<History> {
    let all: Vec<i64> =
        db.all("SELECT seq FROM messages WHERE thread = ?1 ORDER BY seq DESC", [thread], |row| row.get(0))?;
    let (mut messages, mut turns) = (vec![], vec![]);
    let (mut characters, mut bytes) = (offer::CHARACTERS, offer::BYTES);
    for (count, seq) in all.iter().enumerate() {
        let (head, text) = (messages::head(db, *seq)?, messages::excerpt(db, *seq, None, &mut false)?);
        if text.is_empty() {
            continue;
        }
        // Only the words go along, so they say themselves that a script sent them.
        let text = origin::told(origin::script_of(db, *seq)?.as_ref(), text);
        let (length, weight) = (offer::length(&text), serde_json::to_string(&text)?.len() + 100);
        if messages.len() == offer::MESSAGES || length > characters || weight > bytes {
            let omitted = (all.len() - count) as u64;
            return Ok(in_order(messages, &turns, omitted));
        }
        (characters, bytes) = (characters - length, bytes - weight);
        if turns.last() != Some(&head.turn_id) {
            turns.push(head.turn_id);
        }
        messages.push(Said { role: head.role, text, turn: turns.len() - 1, at: head.created_at });
    }
    Ok(in_order(messages, &turns, 0))
}

/// The oldest first, and the turns counted from there.
fn in_order<T>(mut messages: Vec<Said>, turns: &[T], omitted: u64) -> History {
    messages.reverse();
    messages.iter_mut().for_each(|said| said.turn = turns.len() - 1 - said.turn);
    History { messages, omitted }
}
