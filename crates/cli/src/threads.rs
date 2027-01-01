//! `boite threads` and `thread show`: what conversations there are, and what one is at, for their owner, for a mochi
//! and for any other agent.

use crate::{
    ask,
    boite::{Boite, Said, word},
    pending,
    reach::SCRIPT,
    rows::{self, Owned},
    talk::{self, told},
    thread::{drives, target},
    usage,
};
use anyhow::{Result, anyhow};
use api::{
    Empty, ProjectId, ThreadId, agent, code,
    messages::{Light, Message, Part, Role, Text},
    mochis::{self, Watch, WatchState},
    permissions,
    projects::List as Projects,
    questions,
    residents::{
        List as Rows, ListParams as RowsParams, Read as ReadRow, ReadParams as ReadRowParams, Row, View, Ward,
    },
    talk::{ListArchived, ReadParams},
    threads::{AboutParams, Get, GetParams, List, ListParams, Snapshot, Thread, ThreadParams},
    wakes::{JobWake, JobWakeParams, Outcome},
};
use futures_util::future::{join_all, try_join, try_join3};
use serde::Serialize;
use serde_json::json;
use std::{
    cmp::Reverse,
    io::{self, IsTerminal, Read as _},
};

/// The most conversations that a list for the owner has.
const MOST: usize = 200;

pub async fn list(boite: Boite) -> Result<Said> {
    if !boite.args.words.is_empty() {
        usage!("threads lists with no more words; threads find <words> searches");
    }
    let Some(thread_id) = boite.agent else { return of_owner(&boite).await };
    let desk = boite.call::<mochis::Get>(mochis::GetParams { thread_id: Some(thread_id), desk: None }).await;
    match desk {
        Ok(desk) if !desk.profiles.is_empty() => of_mochi(&boite, thread_id, desk.watches).await,
        _ if boite.args.has("--archived") => archived(&boite, thread_id).await,
        _ => talk::list(&boite).await,
    }
}

fn or_none(lines: Vec<String>) -> Vec<String> {
    if lines.is_empty() { vec!["threads: none".into()] } else { lines }
}

async fn archived(boite: &Boite, thread_id: ThreadId) -> Result<Said> {
    let mut found = boite.call::<ListArchived>(ThreadParams { thread_id }).await?;
    if let Some(name) = boite.args.text("--project") {
        found.retain(|one| talk::is_named(one.project.as_ref(), name));
    }
    Said::new(or_none(found.iter().map(rows::archived).collect()), &found)
}

async fn all(boite: &Boite, project_id: Option<ProjectId>, include_archived: bool) -> Result<Vec<Thread>> {
    Ok(boite.call::<List>(ListParams { project_id, include_archived }).await?.read()?)
}

async fn owned(boite: &Boite, thread_id: Option<ThreadId>) -> Result<Owned> {
    let (projects, questions, permissions) = try_join3(
        boite.call::<Projects>(Empty {}),
        boite.call::<questions::List>(AboutParams { thread_id }),
        boite.call::<permissions::List>(AboutParams { thread_id }),
    )
    .await?;
    Ok(Owned { projects, questions, permissions })
}

async fn of_owner(boite: &Boite) -> Result<Said> {
    let archived = boite.args.has("--archived");
    let owned = owned(boite, None).await?;
    let project = boite.args.text("--project").map(|named| rows::of_owner(&owned.projects, named)).transpose()?;
    let mut threads = all(boite, project.map(|project| project.id), archived).await?;
    threads.retain(|thread| {
        thread.archived == archived && thread.parent_thread_id.is_none() && thread.agent_session_id.is_none()
    });
    threads.sort_by_key(|thread| Reverse(thread.updated_at));
    let rows = threads.iter().take(MOST).map(|thread| owned.row(thread)).collect::<Vec<_>>();
    Said::new(or_none(rows.iter().map(rows::listed).collect()), &rows)
}

#[derive(Serialize)]
struct Listed {
    rows: Vec<Row>,
    /// Those of its desk that are in none of its projects.
    desk: Vec<Watch>,
    unavailable: Vec<String>,
}

/// Whether a project of another machine is the one called `<machine>/<name>`.
fn is_away(ward: &Ward, named: &str) -> bool {
    let (Some(machine), Some((there, name))) = (&ward.machine, named.split_once('/')) else { return false };
    let own = ward.name.strip_prefix(machine.as_str()).and_then(|name| name.strip_prefix('/')).unwrap_or(&ward.name);
    let is_start = there.len() >= 6 && ward.id.split('/').next().is_some_and(|core| core.starts_with(there));
    let is_there = told::dashed(there).eq_ignore_ascii_case(&told::dashed(machine)) || is_start;
    is_there && name.trim().to_lowercase() == own.to_lowercase()
}

/// The conversations of its projects, here and on the other machines, then the others of its desk.
async fn of_mochi(boite: &Boite, thread_id: ThreadId, desk: Vec<Watch>) -> Result<Said> {
    let (named, archived) = (boite.args.text("--project"), boite.args.has("--archived"));
    let wards = boite.call::<View>(ThreadParams { thread_id }).await?.projects;
    let there = named.and_then(|named| {
        wards.iter().find(|ward| ward.machine.is_some() && (ward.id == named || is_away(ward, named)))
    });
    let here = match named.filter(|_| there.is_none()) {
        Some(named) => {
            let known = boite.call::<agent::Projects>(ThreadParams { thread_id }).await?;
            let found = rows::project(&known, named, |one| [one.id.as_str(), &one.path, &one.name])?;
            Some(found.id.to_string())
        }
        None => None,
    };
    let rows = |machine: Option<String>, project: Option<String>| {
        boite.call::<Rows>(RowsParams { thread_id, project, archived: archived.then_some(true), machine })
    };
    let mut own = wards.iter().filter(|ward| ward.machine.is_none());
    let is_here = there.is_none() && own.any(|ward| here.as_ref().is_none_or(|id| *id == ward.id));
    let mut listed = Listed { rows: vec![], desk, unavailable: vec![] };
    if is_here {
        listed.rows = rows(None, here.clone()).await?;
    }
    let machines: Vec<_> = match (there, named) {
        (Some(ward), _) => vec![(ward.machine.clone(), ward.id.split_once('/').map(|(_, id)| id.to_string()))],
        (None, Some(_)) => vec![],
        (None, None) => {
            let mut machines: Vec<_> = wards.iter().filter_map(|ward| ward.machine.clone()).collect();
            machines.sort();
            machines.dedup();
            machines.into_iter().map(|machine| (Some(machine), None)).collect()
        }
    };
    for answer in join_all(machines.into_iter().map(|(machine, project)| rows(machine, project))).await {
        match answer {
            Ok(found) => listed.rows.extend(found),
            Err(error) => listed.unavailable.push(error.to_string()),
        }
    }
    let only = there.map(|ward| &ward.id).or(here.as_ref());
    let is_over = |watch: &Watch| matches!(watch.state, WatchState::Archived | WatchState::Done);
    let Listed { rows, desk, .. } = &mut listed;
    desk.retain(|watch| {
        only.is_none_or(|id| watch.project_id.as_ref() == Some(id))
            && is_over(watch) == archived
            && rows.iter().all(|row| (row.id, &row.machine) != (watch.thread_id, &watch.machine))
    });
    let mut lines = or_none(rows.iter().map(rows::listed).chain(desk.iter().map(rows::on_desk)).collect());
    lines.extend(listed.unavailable.iter().map(|why| format!("unavailable: {why}")));
    Said::new(lines, &listed)
}

pub async fn show(boite: Boite) -> Result<Said> {
    let typed = boite.word(0, "a thread id (boite threads lists them)")?;
    if boite.is_owner() {
        return shown(&boite, target(&boite, typed)?.id).await;
    }
    let own = target(&boite, typed);
    let Some(on) = (match own {
        Ok(target) if drives(&boite, &target).await? => Some(target),
        // It may be the name that `boite threads` gives it, which says more than this one reads.
        _ => None,
    }) else {
        return within_reach(&boite, typed).await;
    };
    let params = ReadRowParams { thread_id: boite.thread()?, target: on.id, machine: on.machine.clone() };
    let found = boite.call::<ReadRow>(params).await?;
    let machine = on.machine.as_ref();
    let mut lines = vec![rows::line(&found.thread)];
    lines.extend(rows::woken(found.wake.as_ref()));
    lines.extend(found.questions.iter().flat_map(|question| ask::lines(question, machine)));
    lines.extend(found.permissions.iter().map(|asked| rows::permission(asked, machine)));
    lines.push(rows::last(found.last_answer.as_ref()));
    let mut value = json!(found);
    value["questions"] = found.questions.iter().map(|question| pending::named(machine, question)).collect();
    value["permissions"] = found.permissions.iter().map(|asked| pending::named(machine, asked)).collect();
    Said::new(lines, &value)
}

/// A conversation as an agent sees one that is not its own to drive: who is there, and the last answer. What it asks is
/// its owner's.
async fn within_reach(boite: &Boite, typed: &str) -> Result<Said> {
    let around = talk::around(boite, typed).await?;
    let (thread_id, target) = (boite.thread()?, talk::resolve(typed, &around)?);
    let page = |page| boite.call::<api::talk::Read>(ReadParams { thread_id, target: target.clone(), page });
    let read = page(api::talk::Page { limit: Some(20), ..Default::default() }).await?;
    let is_answer = |entry: &&api::talk::Entry| entry.role == "assistant" && !entry.text.trim().is_empty();
    let text = match read.entries.iter().rfind(is_answer) {
        Some(entry) if entry.length.is_some() => {
            let whole = page(api::talk::Page { entry: Some(entry.id.clone()), ..Default::default() }).await?;
            whole.entries.into_iter().next().map(|entry| entry.text)
        }
        entry => entry.map(|entry| entry.text.clone()),
    };
    let answer = text.and_then(|text| rows::answer(&text));
    let lines = [told::recipient(&read.contact, &around.own.core_id), rows::last(answer.as_ref())];
    Said::new(lines, &json!({ "contact": read.contact, "lastAnswer": answer }))
}

/// The same for the owner.
async fn shown(boite: &Boite, id: ThreadId) -> Result<Said> {
    let ((thread, messages), owned) = try_join(said(boite, id, 20), owned(boite, Some(id))).await?;
    let mut answers = messages.iter().rev().filter(|message| message.head.role == Role::Assistant).map(text);
    let last = answers.find_map(|text| rows::answer(&text));
    let row = owned.row(&thread);
    let mut lines = vec![rows::line(&row), format!("cwd: {}", thread.cwd)];
    lines.extend(rows::woken(thread.wake.as_ref()));
    lines.extend(owned.questions.iter().flat_map(|question| ask::lines(question, None)));
    lines.extend(owned.permissions.iter().map(|asked| rows::permission(asked, None)));
    lines.push(rows::last(last.as_ref()));
    let (questions, permissions) = (&owned.questions, &owned.permissions);
    let detail = json!({
        "thread": api::to_value(&row)?, "questions": api::to_value(questions)?,
        "permissions": api::to_value(permissions)?, "lastAnswer": last, "wake": thread.wake,
    });
    Said::new(lines, &detail)
}

/// A conversation, and the last messages of it.
async fn said(boite: &Boite, thread_id: ThreadId, limit: usize) -> Result<(Thread, Vec<Message>)> {
    let light = Light { full_text: true, ..Light::default() };
    let params = GetParams { limit: Some(limit), light, ..GetParams::page(thread_id) };
    let page = boite.ask::<Get>(&params).await.map_err(|problem| match problem.code {
        code::NOT_FOUND => anyhow!("no thread {thread_id}; boite threads lists them"),
        _ => anyhow!(problem.message),
    })?;
    let Snapshot { thread, shown } = page.read()?;
    Ok((thread, shown.messages.iter().map(|message| message.read()).collect::<Result<_, _>>()?))
}

/// The text of a message, without its calls and its reasoning.
fn text(message: &Message) -> String {
    let texts = message.parts.iter().filter_map(|part| match part.read() {
        Ok(Part::Text(text)) => Some(text.text),
        _ => None,
    });
    texts.collect::<Vec<_>>().join("\n").trim().into()
}

/// Who wrote a message: a script that sends one in the name of its owner is named for what it is.
fn who(message: &Message) -> String {
    match message.parts.first().map(|part| part.read()) {
        Some(Ok(Part::Text(Text { sent_from: Some(from), .. }))) if from.client == SCRIPT => from.client,
        _ => word(&message.head.role),
    }
}

pub async fn read(boite: Boite) -> Result<Said> {
    // A page of it is read as a conversation reads another one, so the owner names the one that does.
    let is_page = ["--before", "--entry", "--offset", "--tool"].iter().any(|option| boite.args.has(option));
    if boite.agent.is_some() || is_page {
        return talk::read(&boite).await;
    }
    let (_, messages) = said(&boite, boite.named_thread()?, boite.args.value("--last")?.unwrap_or(20)).await?;
    let lines = messages.iter().map(|message| (who(message), text(message))).filter(|(_, text)| !text.is_empty());
    let shown = lines.map(|(who, text)| format!("{who}: {text}"));
    Said::new(shown, &messages)
}

/// The most of a job's words that is read, in bytes.
const WORDS: u64 = 16 * 1024;

/// BoiteOS runs this when a job ends, and reads the line: `docs/internals/job-wakes.md`.
pub async fn job_wake(boite: Boite) -> Result<Said> {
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
