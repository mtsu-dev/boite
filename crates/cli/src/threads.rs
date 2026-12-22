//! Conversations from a terminal: `threads` and `thread`, for the owner. An agent has [its own](talk) ways to some.

use crate::{
    ask,
    commands::{Boite, Said},
    delegate, resident, talk,
};
use anyhow::{Context, Result, bail};
use api::{
    Empty, ProjectId, ThreadId, accounts,
    agent::env,
    composer::{Enqueue, EnqueueParams, Standing},
    messages::{Message, Part, Role},
    permissions, projects,
    projects::Project,
    questions,
    threads::{Archive, Create, List, ListParams, Thread, Update},
    turns,
    wakes::{JobWake, JobWakeParams, Outcome},
};
use serde_json::json;
use std::{
    env::var_os,
    io::{self, IsTerminal, Read},
};

pub async fn list(boite: Boite) -> Result<Said> {
    if boite.args.words.first().is_some_and(|word| word != "list") {
        bail!("threads: unknown action {}", boite.args.words[0]);
    }
    boite.no_more_than(1)?;
    if boite.agent.is_some() {
        return match resident::list(&boite).await? {
            Some(said) => Ok(said),
            None => talk::list(boite).await,
        };
    }
    let projects = boite.call::<projects::List>(Empty {}).await?;
    let project_id = boite.args.text("--project").map(|named| named_project(&projects, named)).transpose()?;
    let archived = boite.args.has("--archived");
    let mut threads = all(&boite, project_id, archived).await?;
    threads.retain(|thread| thread.archived == archived && thread.parent_thread_id.is_none());
    Said::new(threads.iter().map(|thread| line(thread, &projects)), &threads)
}

async fn all(boite: &Boite, project_id: Option<ProjectId>, include_archived: bool) -> Result<Vec<Thread>> {
    Ok(boite.call::<List>(ListParams { project_id, include_archived }).await?.read()?)
}

fn line(thread: &Thread, projects: &[Project]) -> String {
    let status = json!(thread.status);
    let away = match (thread.archived, thread.done_at) {
        (true, Some(_)) => ",done",
        (true, None) => ",archived",
        _ => "",
    };
    let mut line = format!("{} {}{away} {:?}", thread.id, status.as_str().unwrap_or_default(), thread.title);
    if let Some(project) = projects.iter().find(|project| Some(project.id) == thread.project_id) {
        line += &format!(" project={:?}", project.name);
    }
    if let Some(branch) = &thread.branch {
        line += &format!(" branch={branch}");
    }
    if thread.open_questions > 0 {
        line += &format!(" questions={}", thread.open_questions);
    }
    line
}

/// A project by its id, its name or its folder.
fn named_project(projects: &[Project], named: &str) -> Result<ProjectId> {
    let is_it = |project: &&Project| {
        project.id.as_str() == named || project.path == named || project.name.eq_ignore_ascii_case(named)
    };
    match projects.iter().filter(is_it).collect::<Vec<_>>()[..] {
        [project] => Ok(project.id),
        [] => bail!("no project {named} in Boite: boite projects lists them"),
        _ => bail!("several projects are named {named}: name one by its id"),
    }
}

fn thread_id(boite: &Boite) -> Result<ThreadId> {
    boite.word(0, "a thread id: boite threads lists them")?.parse().map_err(anyhow::Error::msg)
}

async fn said(boite: &Boite, thread_id: ThreadId, limit: u32) -> Result<Vec<Message>> {
    let params = json!({ "threadId": thread_id, "limit": limit });
    let page = boite.call::<api::messages::List>(serde_json::from_value(params)?).await?;
    Ok(page.messages.iter().map(|message| message.read()).collect::<Result<_, _>>()?)
}

/// The text of a message, without its calls and its reasoning.
fn text(message: &Message) -> String {
    let texts = message.parts.iter().filter_map(|part| match part.read() {
        Ok(Part::Text(text)) => Some(text.text),
        _ => None,
    });
    texts.collect::<Vec<_>>().join("\n").trim().into()
}

pub async fn read(boite: Boite) -> Result<Said> {
    if boite.agent.is_some() {
        return talk::read(boite).await;
    }
    boite.no_more_than(1)?;
    let messages = said(&boite, thread_id(&boite)?, boite.args.value("--last")?.unwrap_or(20)).await?;
    let lines = messages.iter().map(|message| (message.head.role, text(message))).filter(|(_, text)| !text.is_empty());
    let shown = lines.map(|(role, text)| format!("{}: {text}", json!(role).as_str().unwrap_or_default()));
    Said::new(shown, &messages)
}

/// The most of a job's words that is read, in bytes.
const WORDS: u64 = 16 * 1024;

/// BoiteOS runs this when a job ends, and reads the line: `docs/internals/job-wakes.md`.
pub async fn job_wake(boite: Boite) -> Result<Said> {
    // The wake script may still have the thread of the job, which alone makes no agent.
    if [env::URL, env::TOKEN].iter().any(|name| var_os(name).is_some_and(|value| !value.is_empty())) {
        bail!("boite threads job-wake is owner-only outside the agent environment: BoiteOS runs it as the owner");
    }
    boite.no_more_than(2)?;
    let thread_id = boite.word(0, "a thread id and a BoiteOS job id, with the wake text on stdin")?.into();
    let job = boite.word(1, "a BoiteOS job id after the thread id, with the wake text on stdin")?.into();
    let mut said = vec![];
    if !io::stdin().is_terminal() {
        io::stdin().take(WORDS).read_to_end(&mut said)?;
    }
    let text = String::from_utf8_lossy(&said).into();
    let outcome = boite.call::<JobWake>(JobWakeParams { thread_id, job, text }).await?;
    let line = match &outcome {
        Outcome::Started { .. } => "started".into(),
        Outcome::Queued => "queued".into(),
        Outcome::Duplicate => "duplicate".into(),
        Outcome::Ignored { reason } => format!("ignored: {reason}"),
    };
    Said::new([format!("job-wake: {line}")], &outcome)
}

pub async fn show(boite: Boite) -> Result<Said> {
    boite.no_more_than(1)?;
    if boite.agent.is_some() {
        return resident::show(&boite).await;
    }
    let id = thread_id(&boite)?;
    let threads = all(&boite, None, true).await?;
    let thread = threads.iter().find(|thread| thread.id == id).with_context(|| format!("no thread {id}"))?;
    let projects = boite.call::<projects::List>(Empty {}).await?;
    let asked = || permissions::ListParams { thread_id: Some(id) };
    let questions = boite.call::<questions::List>(asked()).await?;
    let permissions = boite.call::<permissions::List>(asked()).await?;
    let messages = said(&boite, id, 20).await?;
    let mut answers = messages.iter().rev().filter(|message| message.head.role == Role::Assistant).map(text);
    let last = answers.find(|text| !text.is_empty());
    let mut lines = vec![line(thread, &projects), format!("cwd: {}", thread.cwd)];
    lines.extend(questions.iter().flat_map(ask::lines));
    lines.extend(permissions.iter().map(|permission| {
        let about = permission.description.as_deref().unwrap_or_default();
        format!("permission {} ({id}): {} {about}", permission.id, permission.tool_name).trim_end().to_string()
    }));
    lines.push(format!("last answer: {}", last.as_deref().unwrap_or("(none)")));
    let detail = json!({ "thread": thread, "questions": questions, "permissions": permissions, "lastAnswer": last });
    Said::new(lines, &detail)
}

/// On the agent of the last conversation of the project, or of any, unless `--model` names another.
pub async fn new(boite: Boite) -> Result<Said> {
    if boite.agent.is_some() {
        return talk::new(boite).await;
    }
    if boite.args.has("--machine") {
        bail!("--machine is for an agent: the app starts a conversation on any machine it is connected to");
    }
    let prompt = boite.rest(1, "a prompt after the project")?;
    let projects = boite.call::<projects::List>(Empty {}).await?;
    let project = named_project(&projects, boite.word(0, "a project: boite projects lists them")?)?;
    let threads = all(&boite, None, true).await?;
    let last = threads.iter().find(|thread| thread.project_id == Some(project)).or(threads.first());
    let accounts = boite.call::<accounts::List>(Empty {}).await?;
    let (provider, model) = match boite.args.text("--model") {
        Some(named) => {
            let (provider, model) = named.split_once('/').context("--model is <provider>/<model>")?;
            (Some(provider.to_string()), Some(model.to_string()))
        }
        None => (last.map(|thread| thread.provider_id.clone()), last.and_then(|thread| thread.model.clone())),
    };
    let same = last.filter(|thread| Some(&thread.provider_id) == provider.as_ref()).map(|thread| thread.account_id);
    let mut usable = accounts.iter().filter(|account| provider.as_ref().is_none_or(|id| *id == account.provider_id));
    let account = usable.clone().find(|account| Some(account.id) == same).or_else(|| usable.next());
    let account = account.with_context(|| format!("no account for {}", provider.unwrap_or("any agent".into())))?;
    let params = json!({
        "projectId": project, "providerId": account.provider_id, "accountId": account.id, "model": model,
        "effort": boite.args.text("--effort"), "speed": boite.args.text("--speed"), "context": delegate::context(&boite.args)?,
        "title": boite.args.text("--title"),
        "worktree": boite.args.has("--worktree").then(|| json!({})),
        "permissionMode": last.map(|thread| thread.permission_mode).unwrap_or_default(),
    });
    let thread = boite.call::<Create>(serde_json::from_value(params)?).await?.read()?;
    let params = json!({ "threadId": thread.id, "prompt": prompt });
    let turn = boite.call::<turns::Start>(serde_json::from_value(params)?).await?;
    let lines = [
        format!("thread: {}", thread.id),
        format!("cwd: {}", thread.cwd),
        format!("agent: {} {}", thread.provider_id, thread.model.as_deref().unwrap_or("default")),
        format!("turn: {}", turn.id),
    ];
    Said::new(lines, &json!({ "thread": thread, "turn": turn }))
}

/// What the owner says, as in the app. An agent writes a letter, as `send` does.
pub async fn send(boite: Boite) -> Result<Said> {
    if boite.agent.is_some() {
        return delegate::send(boite).await;
    }
    let (thread_id, prompt) = (thread_id(&boite)?, boite.rest(1, "a text after the thread id")?);
    let client_request_id = delegate::request(&boite);
    let sent = boite.call::<Enqueue>(EnqueueParams { thread_id, prompt, client_request_id }).await?;
    let status = match sent.status {
        Standing::Queued => "queued",
        Standing::Held => "held",
        Standing::Sent => "sent",
    };
    let mut lines = vec![format!("request: {}", sent.request_id), format!("status: {status}")];
    lines.extend(sent.turn_id.map(|turn| format!("turn: {turn}")));
    lines.extend(sent.reason.clone());
    Said::new(lines, &sent)
}

pub async fn rename(boite: Boite) -> Result<Said> {
    if boite.agent.is_some() {
        return resident::rename(&boite).await;
    }
    let params = json!({ "threadId": thread_id(&boite)?, "title": boite.rest(1, "a title after the thread id")? });
    let thread = boite.call::<Update>(serde_json::from_value(params)?).await?.read()?;
    Said::new([format!("renamed: {} {:?}", thread.id, thread.title)], &thread)
}

pub async fn done(boite: Boite) -> Result<Said> {
    boite.no_more_than(1)?;
    if let Some(own) = boite.agent {
        let is_other = boite.args.words.first().is_some_and(|word| *word != own.to_string());
        return if is_other { resident::done(&boite).await } else { talk::done(boite).await };
    }
    if boite.args.has("--now") {
        bail!("thread done --now is for an agent's own thread: boite thread done --now");
    }
    let params = json!({ "threadId": thread_id(&boite)?, "archived": true, "onlyIfIdle": true });
    let thread = boite.call::<Archive>(serde_json::from_value(params)?).await?.read()?;
    Said::new([format!("done: {} {:?}", thread.id, thread.title)], &thread)
}
