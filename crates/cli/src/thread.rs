//! `boite thread`: what the owner does to a conversation, a mochi to one of its projects, and any agent to its own.

use crate::{
    boite::{Boite, Said, word},
    rows, usage,
};
use anyhow::{Result, anyhow};
use api::{
    Empty, ThreadId,
    agent::{Finish, FinishParams, Leaves},
    code,
    composer::{Enqueue, EnqueueParams, Enqueued, Standing},
    letters::{Address, Letter, Origin},
    moves::{Move, MoveParams},
    projects::List as Projects,
    residents::{Act, ActParams, Action, ReadParams, View},
    talk::{Get as Talk, Send, SendParams, Unarchive, UnarchiveParams},
    threads::{Archive, Remove, ThreadParams, Update},
    trash::{Deleted, Restore},
    turns::{Start, Stop, StopParams},
    worktrees::{FolderAction, RecoverFolder, RecoverParams},
};
use serde::Deserialize;
use serde_json::{Value, json};

const WHICH: &str = "a thread id (boite threads lists them)";

/// A conversation as it is typed: its id, after its machine and a `/` where that is another one.
pub struct Target {
    pub id: ThreadId,
    pub machine: Option<String>,
}

pub fn target(boite: &Boite, typed: &str) -> Result<Target> {
    let (machine, id) = match typed.rsplit_once('/') {
        Some((machine, id)) if !machine.is_empty() => (Some(machine.to_string()), id),
        _ => (None, typed),
    };
    if let (true, Some(machine)) = (boite.is_owner(), &machine) {
        usage!("{typed} is a thread of {machine}; the owner drives it from that machine");
    }
    let id = id.trim_start_matches('@').parse();
    Ok(Target { id: id.map_err(|_| anyhow!("no thread {typed}; boite threads lists them"))?, machine })
}

fn named(boite: &Boite) -> Result<Target> {
    target(boite, boite.word(0, WHICH)?)
}

/// Whether a conversation is the agent's to drive: any that a mochi names, and those that the one of the contacts
/// started.
pub async fn drives(boite: &Boite, Target { id, machine }: &Target) -> Result<bool> {
    let view = boite.call::<View>(ThreadParams { thread_id: boite.thread()? }).await?;
    Ok(view.agent_id.is_some() || (machine.is_none() && view.started.is_some_and(|started| started.contains(id))))
}

async fn act(boite: &Boite, on: Target, action: Action, more: impl FnOnce(&mut ActParams)) -> Result<Said> {
    let on = ReadParams { thread_id: boite.thread()?, target: on.id, machine: on.machine };
    let mut asked = ActParams { on, action, title: None, project: None, recovery: None };
    more(&mut asked);
    let acted = boite.call::<Act>(asked).await?;
    Said::new([rows::line(&acted.thread)], &acted)
}

/// `--now` is of an agent that ends its own conversation, and of nothing else.
fn not_now(boite: &Boite) -> Result<()> {
    if boite.args.has("--now") {
        usage!("thread done --now is for an agent's own thread: boite thread done --now");
    }
    Ok(())
}

pub async fn stop(boite: Boite) -> Result<Said> {
    let on = named(&boite)?;
    not_now(&boite)?;
    if !boite.is_owner() {
        return act(&boite, on, Action::Stop, |_| {}).await;
    }
    let done = boite.call::<Stop>(StopParams { thread_id: on.id, expected_turn_id: None }).await?;
    let mut lines = vec![format!("stopped: {}", if done.stopped { "yes" } else { "no, nothing was running" })];
    lines.extend(awaiting(done.pending));
    Said::new(lines, &done)
}

fn awaiting(stops: Option<u32>) -> Option<String> {
    let stops = stops.filter(|stops| *stops > 0)?;
    Some(format!("stops awaiting another machine: {stops}"))
}

pub async fn done(boite: Boite) -> Result<Said> {
    if boite.args.words.is_empty() {
        if boite.is_owner() {
            usage!("thread done needs a thread id (boite threads lists them)");
        }
        return finish(&boite).await;
    }
    let on = named(&boite)?;
    if on.machine.is_none() && boite.agent == Some(on.id) {
        return finish(&boite).await;
    }
    not_now(&boite)?;
    if !boite.is_owner() {
        return act(&boite, on, Action::Done, |_| {}).await;
    }
    let params = json!({ "threadId": on.id, "archived": true, "onlyIfIdle": true });
    let thread = boite.call::<Archive>(serde_json::from_value(params)?).await?;
    Said::new([format!("done: {}", on.id)], &thread)
}

/// An agent is done with its own conversation.
async fn finish(boite: &Boite) -> Result<Said> {
    let now = boite.args.has("--now");
    let done = boite.call::<Finish>(FinishParams { thread_id: boite.thread()?, now: now.then_some(true) }).await?;
    let line = match done.when {
        Leaves::TurnEnd if now => "This thread goes to Done when this turn ends, read or not; the user can restore it.",
        Leaves::TurnEnd => {
            "This thread goes to Done when this turn ends, or once the user has read your answer if they have not yet; \
             the user can restore it."
        }
        Leaves::Read => "This thread goes to Done once the user has read your answer; the user can restore it.",
        Leaves::Done => "This thread is in Done; the user can restore it.",
    };
    Said::new([line.into()], &done)
}

pub async fn archive(boite: Boite) -> Result<Said> {
    let on = named(&boite)?;
    not_now(&boite)?;
    if boite.is_owner() { put(&boite, on.id, true).await } else { act(&boite, on, Action::Archive, |_| {}).await }
}

async fn put(boite: &Boite, thread_id: ThreadId, archived: bool) -> Result<Said> {
    let params = json!({ "threadId": thread_id, "archived": archived });
    let thread = serde_json::from_str::<Value>(boite.call::<Archive>(serde_json::from_value(params)?).await?.text())?;
    let what = if archived { "archived" } else { "unarchived" };
    let pending = thread["pendingRemoteStops"].as_u64().and_then(|stops| u32::try_from(stops).ok());
    Said::new([format!("{what}: {thread_id}")].into_iter().chain(awaiting(pending)), &thread)
}

pub async fn unarchive(boite: Boite) -> Result<Said> {
    let on = named(&boite)?;
    not_now(&boite)?;
    if boite.is_owner() {
        return put(&boite, on.id, false).await;
    }
    if drives(&boite, &on).await? {
        return act(&boite, on, Action::Unarchive, |_| {}).await;
    }
    if on.machine.is_some() {
        usage!("thread unarchive needs a local id from boite threads --archived");
    }
    let done = boite.call::<Unarchive>(UnarchiveParams { thread_id: boite.thread()?, target: on.id }).await?;
    Said::new([format!("unarchived: {}", done.id)], &done)
}

pub async fn remove(boite: Boite) -> Result<Said> {
    let on = named(&boite)?;
    not_now(&boite)?;
    boite.owner_only("deleting a thread")?;
    let done = boite.call::<Remove>(ThreadParams { thread_id: on.id }).await?;
    Said::new([format!("removed: {}", on.id)], &done)
}

pub async fn deleted(boite: Boite) -> Result<Said> {
    boite.owner_only("listing deleted conversations")?;
    if !boite.args.words.is_empty() {
        usage!("thread deleted takes no arguments");
    }
    let answer = boite.call::<Deleted>(Empty {}).await?;
    let row = |one: &api::trash::DeletedThread| {
        format!("{} {} deleted {}", one.thread.id, json!(one.thread.title), one.deleted_at.iso())
    };
    let mut lines: Vec<_> = answer.read()?.iter().map(row).collect();
    if lines.is_empty() {
        lines.push("deleted conversations: none".into());
    }
    Said::new(lines, &answer)
}

pub async fn restore(boite: Boite) -> Result<Said> {
    boite.owner_only("restoring a deleted conversation")?;
    if boite.args.words.len() > 1 {
        usage!("thread restore takes one id");
    }
    let on = target(&boite, boite.word(0, "an id from boite thread deleted")?)?;
    let thread = boite.call::<Restore>(ThreadParams { thread_id: on.id }).await?;
    Said::new([format!("restored: {}", on.id)], &thread)
}

pub async fn rename(boite: Boite) -> Result<Said> {
    let on = named(&boite)?;
    let title = boite.text(1, "thread rename needs a title after the thread id")?;
    if !boite.is_owner() {
        return act(&boite, on, Action::Rename, |asked| asked.title = Some(title)).await;
    }
    let params = json!({ "threadId": on.id, "title": title });
    let thread = boite.call::<Update>(serde_json::from_value(params)?).await?.read()?;
    Said::new([format!("renamed: {} {}", thread.id, json!(thread.title))], &thread)
}

/// `thread move <project> <id>`: a conversation that is not the agent's own.
pub async fn go(boite: &Boite) -> Result<Said> {
    let (named, on) = (boite.word(0, "a project")?, target(boite, boite.word(1, "a thread id")?)?);
    if !boite.is_owner() {
        let project = named.to_string();
        return act(boite, on, Action::Move, |asked| asked.project = Some(project)).await;
    }
    let projects = boite.call::<Projects>(Empty {}).await?;
    let project = rows::of_owner(&projects, named)?;
    let params = MoveParams { thread_id: on.id, project_id: project.id, stop_background: None };
    let moved = boite.call::<Move>(params).await?.read()?;
    let lines = [format!("moved: {}", moved.id), format!("project: {}", project.name), format!("cwd: {}", moved.cwd)];
    Said::new(lines, &moved)
}

pub async fn recover(boite: Boite) -> Result<Said> {
    let on = named(&boite)?;
    let (typed, project) = (boite.word(1, "check, worktree or folder")?, boite.args.words.get(2));
    let recovery = match typed {
        "check" => FolderAction::Check,
        "worktree" => FolderAction::Worktree,
        "folder" => FolderAction::Folder,
        other => usage!("thread recover: {other} is not check, worktree or folder"),
    };
    let project = match (recovery, project) {
        (FolderAction::Folder, _) => Some(boite.text(2, "thread recover <id> folder needs the project to work in")?),
        (_, Some(_)) => usage!("thread recover {typed} takes no project"),
        (_, None) => None,
    };
    if !boite.is_owner() {
        let more = |asked: &mut ActParams| (asked.recovery, asked.project) = (Some(recovery), project);
        let mut said = act(&boite, on, Action::Recover, more).await?;
        let gone = said.value["thread"]["folderGone"].as_str().map(str::to_string);
        said.output.extend(recovered(gone, None).into_iter().map(|line| line + "\n"));
        return Ok(said);
    }
    let project_id = match project {
        Some(named) => Some(rows::of_owner(&boite.call::<Projects>(Empty {}).await?, &named)?.id),
        None => None,
    };
    let params = RecoverParams { thread_id: on.id, action: recovery, project_id };
    let thread = boite.call::<RecoverFolder>(params).await?.read()?;
    let gone = thread.folder_gone.as_ref().map(|gone| gone.path.clone());
    let lines = [format!("thread: {}", thread.id)].into_iter().chain(recovered(gone, Some(&thread.cwd)));
    Said::new(lines, &thread)
}

fn recovered(gone: Option<String>, cwd: Option<&String>) -> Vec<String> {
    match (gone, cwd) {
        (Some(path), _) => vec![
            format!("folder still gone: {path}"),
            "Put it back and check again, or continue in a fresh worktree or another project's folder.".into(),
        ],
        (None, Some(cwd)) => vec![format!("cwd: {cwd}")],
        (None, None) => vec!["folder: in place".into()],
    }
}

pub async fn send(boite: Boite) -> Result<Said> {
    let on = named(&boite)?;
    let text = boite.text(1, "thread send needs a text after the thread id")?;
    if boite.is_owner() { say(&boite, on.id, text).await } else { write(&boite, on, text).await }
}

/// As the owner does in the app: behind what waits, or at once.
async fn say(boite: &Boite, thread_id: ThreadId, prompt: String) -> Result<Said> {
    let params = EnqueueParams { thread_id, prompt, client_request_id: boite.request_id() };
    let sent = match boite.ask::<Enqueue>(&params).await {
        // An older core has no such list.
        Err(problem) if problem.code == code::UNKNOWN_METHOD => {
            let turn = boite.call::<Start>(serde_json::from_value(json!(params))?).await?;
            let request_id = params.client_request_id;
            Enqueued { request_id, status: Standing::Sent, turn_id: Some(turn.id), reason: None }
        }
        sent => sent.map_err(|problem| anyhow!(problem.message))?,
    };
    let mut lines = vec![format!("request: {}", sent.request_id), format!("status: {}", word(&sent.status))];
    lines.extend(sent.turn_id.map(|turn| format!("turn: {turn}")));
    lines.extend(sent.reason.clone());
    Said::new(lines, &sent)
}

/// As an agent: a letter, which is a direction where a mochi writes to one of its projects.
pub async fn write(boite: &Boite, Target { id, machine }: Target, text: String) -> Result<Said> {
    let (thread_id, request_id) = (boite.thread()?, boite.request_id());
    let letter = match machine {
        Some(machine) => {
            let params = json!({
                "threadId": thread_id, "machine": machine, "target": id, "text": text, "requestId": request_id,
            });
            // That machine checks that it is one of the projects of the mochi.
            let sent = Letter::deserialize(boite.raw("resident.send", params).await?)?;
            Letter { origin: Origin::Resident, ..sent }
        }
        None => {
            let own = boite.call::<Talk>(ThreadParams { thread_id }).await?.own;
            let to = Address { core_id: own.core_id, thread_id: id };
            boite.call::<Send>(SendParams { thread_id, to, text, reply_to: None, request_id }).await?
        }
    };
    let [who, then] = if letter.origin == Origin::Resident {
        ["a personal mochi", "Only a started, entrusted or watched thread wakes you. Do not poll."]
    } else {
        ["agent", "Its answer comes back as an agent message; do not poll."]
    };
    let lines = [
        format!("message: {}", letter.id),
        format!("status: {}", word(&letter.status)),
        format!("as: {who}"),
        then.into(),
    ];
    Said::new(lines, &letter)
}
