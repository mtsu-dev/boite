//! A conversation on its way out: where it can go, and all that is sent of it.

use super::{
    DOOR_CLOSED, Move,
    offer::{self, Agent, Answer, Asked, History, Identity, Match, Offer, Said},
    put, settled, source, work,
};
use crate::{
    App,
    error::{Error, Result, refuse},
    group::{self, Member, ask},
    messages,
    router::Ctx,
    store::Db,
};
use api::{
    ThreadId,
    moves::{Link, Target},
    projects::Project,
    threads::{PermissionMode, Thread, ThreadParams},
};
use base64::prelude::{BASE64_STANDARD, Engine};
use futures_util::future::join_all;
use std::{
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::time::timeout;

/// How long to answer somebody who looks on.
const SOON: Duration = Duration::from_secs(8);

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

pub async fn ask(app: &'static App, member: &Member, asked: &Asked) -> Result<Answer> {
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
pub async fn hand_over(app: &'static App, id: ThreadId, request: &str, to: Target, folder: &Path) -> Result<()> {
    let (thread, project, member) = app.write(|tx| {
        settled(tx, id)?;
        let (thread, project) = source(tx, id)?;
        Ok((thread, project, group::member(tx, &to.core_id)?))
    })?;
    let (identity, head) = work::identity(project.path.as_ref()).await?;
    let cwd = head.is_some().then(|| Path::new(&thread.cwd));
    let there = over_there(app, &member, &project, &identity, cwd, &to.project_id).await?;
    app.write(|tx| {
        let to = Some(Target { project: there.project.clone(), ..to.clone() });
        let now = Move { to, ..tx.get(id)? };
        put(tx, &now)
    })?;
    let workspace = match cwd {
        Some(cwd) => {
            // A branch that takes its name has none for a moment.
            let alone = app.repositories.lock(PathBuf::from(&project.path)).await;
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
            let _alone = app.repositories.lock(PathBuf::from(&project.path)).await;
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
