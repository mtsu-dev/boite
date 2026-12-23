//! `thread new`, `thread model`, `thread move` and `thread propose-move`: where a conversation works, and on what.

use crate::{
    boite::{Boite, Said},
    delegate::context,
    thread, usage,
};
use anyhow::{Result, bail};
use api::{
    ThreadId,
    agent::{Applies, ModelSet, Pick, SetModel, SpawnThread},
    mochis,
    moves::{AgentMove, AgentMoveParams, Propose, ProposeParams, When},
    threads::CreateFromPrompt,
};
use serde_json::json;

const PROJECT: &str = "a project name, id or folder (boite projects lists them)";
const BRIEF: &str = "thread new needs a brief after the project";

pub async fn new(boite: Boite) -> Result<Said> {
    let Some(thread_id) = boite.agent else { return of_owner(&boite).await };
    let args = &boite.args;
    let params = json!({
        "threadId": thread_id, "project": boite.word(0, PROJECT)?, "prompt": boite.text(1, BRIEF)?,
        "requestId": boite.request_id(), "title": args.text("--title"),
        "worktree": args.has("--worktree").then_some(true), "model": args.text("--model"),
        "effort": args.text("--effort"), "speed": args.text("--speed"), "context": context(args)?,
        "machine": args.text("--machine"),
    });
    let spawned = boite.call::<SpawnThread>(serde_json::from_value(params)?).await?;
    let desk = boite.call::<mochis::Get>(mochis::GetParams { thread_id: Some(thread_id), desk: None }).await;
    let is_mochi = desk.is_ok_and(|desk| !desk.profiles.is_empty());
    let (thread, machine) = (spawned.thread.read()?, spawned.machine.clone().or_else(|| args.own("--machine")));
    let mut lines = vec![
        format!("thread: {}", thread.id),
        format!("title: {}", thread.title),
        format!("project: {}", spawned.project),
    ];
    lines.extend(machine.iter().map(|machine| format!("machine: {machine}")));
    lines.push(format!("cwd: {}", thread.cwd));
    lines.extend(thread.branch.as_ref().map(|branch| format!("branch: {branch}")));
    lines.push(format!("agent: {} {}", thread.provider_id, thread.model.as_deref().unwrap_or("default")));
    lines.push(format!("address: {}/{}", spawned.address.core_id, spawned.address.thread_id));
    lines.push(if is_mochi {
        let there = machine.map(|machine| format!("{machine}/")).unwrap_or_default();
        format!(
            "It is on your desk; each turn it ends wakes you with an event, so do not poll. boite send {there}{} \
             <text> steers it.",
            thread.id
        )
    } else {
        "Its first answer comes back to you as a message; do not poll. boite send <address> <text> steers it.".into()
    });
    Said::new(lines, &spawned)
}

/// From a terminal, the brief is the owner's own prompt. It runs on what the last conversation of the project does.
async fn of_owner(boite: &Boite) -> Result<Said> {
    let args = &boite.args;
    if args.has("--machine") {
        usage!("thread new --machine is for an agent in a thread; from a terminal, reach that machine with --core");
    }
    let (project, prompt) = (boite.word(0, "a project name, id or folder")?, boite.text(1, BRIEF)?);
    let request_id = boite.request_id();
    let is_safe = |letter: char| letter.is_ascii_alphanumeric() || "_-".contains(letter);
    if !(8..=128).contains(&request_id.len()) || !request_id.chars().all(is_safe) {
        usage!("--request-id needs 8 to 128 URL-safe characters");
    }
    let params = json!({
        "project": project, "prompt": prompt, "clientRequestId": request_id, "sourceThreadId": args.text("--thread"),
        "title": args.text("--title"), "model": args.text("--model"), "effort": args.text("--effort"),
        "speed": args.text("--speed"), "worktree": args.has("--worktree").then_some(true), "context": context(args)?,
    });
    let made = boite.call::<CreateFromPrompt>(serde_json::from_value(params)?).await?;
    let thread = made.thread.read()?;
    let lines = [
        format!("thread: {}", thread.id),
        format!("title: {}", thread.title),
        format!("project: {}", made.project),
        format!("cwd: {}", thread.cwd),
        format!("agent: {} {}", thread.provider_id, thread.model.as_deref().unwrap_or("default")),
        format!("turn: {}", made.turn.id),
    ];
    Said::new(lines, &json!({ "thread": thread, "turn": made.turn }))
}

/// `--thread` names the conversation to change here, and not the one that speaks.
pub async fn model(boite: Boite) -> Result<Said> {
    let args = &boite.args;
    if args.words.len() > 1 || ["--speed", "--model", "--machine"].iter().any(|option| args.has(option)) {
        usage!("thread model [provider/model] [--account <id>] [--effort <level>] [--thread <local-id>] [--now]");
    }
    let Some(source) = boite.agent else { bail!("thread model is for an agent: the owner picks a model in the app") };
    let params = json!({
        "threadId": source, "target": args.text("--thread"), "model": args.words.first(),
        "account": args.text("--account"), "effort": args.text("--effort"), "now": args.has("--now").then_some(true),
    });
    let set = boite.call::<SetModel>(serde_json::from_value(params)?).await?;
    let ModelSet { thread_id, provider_id, account_id, pick: Pick { model, effort, speed }, .. } = &set;
    let [model, effort, speed] = [(model, "default"), (effort, "default"), (speed, "standard")]
        .map(|(picked, other)| picked.as_deref().unwrap_or(other));
    let line = format!("{thread_id} {provider_id}/{model} effort={effort} speed={speed} account={account_id}");
    Said::new([line, applies(&set, source)], &set)
}

/// When the choice starts to run, and what the turn at work runs on until then.
fn applies(set: &ModelSet, source: ThreadId) -> String {
    let (id, is_asked, is_stopping) = (set.thread_id, set.asked == Some(true), set.stopping == Some(true));
    let old = set.running.as_ref().map(|Pick { model, effort, .. }| {
        let or_default = |picked: &Option<String>| picked.clone().unwrap_or_else(|| "default".into());
        format!("{}/{} ({} effort)", set.provider_id, or_default(model), or_default(effort))
    });
    let told = match (set.when, old) {
        (Applies::Current, _) => return "current".into(),
        (Applies::Unchanged, _) => return "unchanged".into(),
        (Applies::Now, _) if is_stopping => {
            let asked = if is_asked { "Waiting for the owner's approval in this conversation. " } else { "" };
            format!(
                "{asked}Its turn is already stopping: the change applies once it ends, and it goes on only when boite \
                 delegate resume continues it."
            )
        }
        (Applies::Now, None) if !is_asked => return "Switched now: its next turn runs on the new model.".into(),
        (Applies::Now, old) => {
            let stop = old.map_or("t switches".into(), |old| {
                format!(
                    "ts running turn stops (it runs on {old} until then) and it continues on the new model with a note"
                )
            });
            let asked = "Waiting for the owner's approval in this conversation; then i";
            format!("{}{stop}.", if is_asked { asked } else { "I" })
        }
        (Applies::TurnEnd, old) if id == source => format!(
            "Applies from your next turn, once this turn ends successfully and after any owner approval; this turn \
             keeps running on {}.",
            old.as_deref().unwrap_or("the current model")
        ),
        (Applies::TurnEnd, old) => {
            let both = old.map_or(" ends".into(), |old| format!(" and {id}'s running turn (on {old} until then) end"));
            format!(
                "Applies once this turn{both} successfully, after any owner approval. If {id} is your subagent and \
                 stops or fails first, it switches before boite delegate resume continues it; --now stops its turn to \
                 switch at once."
            )
        }
    };
    told + " Do not wait or retry."
}

/// `thread move <project>` is of the agent's own conversation, and `thread move <project> <thread-id>` of another.
pub async fn go(boite: Boite) -> Result<Said> {
    let is_id = |typed: &String| typed.rsplit('/').next().is_some_and(|id| id.starts_with("thr_"));
    if boite.args.words.len() == 2 && boite.args.words.last().is_some_and(is_id) {
        return thread::go(&boite).await;
    }
    let project = boite.text(0, "thread move needs a project name, id or folder")?;
    let Some(thread_id) = boite.agent else { usage!("thread move needs a project, then a thread id") };
    let moved = boite.call::<AgentMove>(AgentMoveParams { thread_id, project }).await?;
    let place = format!("{} ({})", moved.project, moved.project_path);
    let folder = moved.cwd.clone().unwrap_or_else(|| format!("a new folder of {}", moved.project_path));
    let background = if moved.stops_background { " Background work stops then." } else { "" };
    let line = match moved.when {
        When::TurnEnd => format!("Moves to {place} when this turn ends; the next turn starts in {folder}.{background}"),
        When::Done => format!("Moved to {place}; the next turn starts in {folder}.{background}"),
    };
    Said::new([line], &moved)
}

pub async fn propose_move(boite: Boite) -> Result<Said> {
    let params =
        ProposeParams { thread_id: boite.thread()?, reason: boite.text(0, "thread propose-move needs a reason")? };
    let done = boite.call::<Propose>(params).await?;
    Said::new(["Move proposed. The owner chooses the destination in the thread.".into()], &done)
}
