//! What a mochi reads and does from its terminal in the conversations of the projects: `thread` and `answer`.

use crate::{
    ask,
    boite::{Boite, Said, word},
    threads::named_project,
};
use anyhow::{Context, Result, bail};
use api::{
    Empty, ThreadId,
    mochis::{Get, GetParams, Watch, WatchState},
    moves::{Move, MoveParams},
    projects,
    questions::Question,
    residents::{Act, ActParams, Action, Answer, AnswerParams, List, ListParams, Read, ReadParams, Row, View},
    threads::ThreadParams,
    worktrees::FolderAction,
};
use serde_json::json;

fn line(row: &Row) -> String {
    let away = match (row.archived, row.done) {
        (true, Some(true)) => ",done",
        (true, _) => ",archived",
        (false, _) => "",
    };
    let facts = [
        row.project.as_ref().map(|project| format!("project={project:?}")),
        row.branch.as_ref().map(|branch| format!("branch={branch}")),
        (row.questions > 0).then(|| format!("questions={}", row.questions)),
        (row.permissions > 0).then(|| format!("permissions={}", row.permissions)),
        row.pull_request.as_ref().map(|pull| format!("pr=#{}:{}", pull.number, word(&pull.state))),
        row.folder_gone.as_ref().map(|gone| format!("folder-gone={gone:?}")),
    ];
    let facts: String = facts.into_iter().flatten().map(|fact| format!(" {fact}")).collect();
    format!("{} {}{away} {:?}{facts}", row.id, word(&row.status), row.title)
}

fn on_desk(watch: &Watch) -> String {
    let pull = watch.pull_request.as_ref().map(|pull| format!(" pr=#{}:{}", pull.number, word(&pull.state)));
    let stalled = if watch.stalled_since.is_some() { " stalled" } else { "" };
    let (state, origin) = (word(&watch.state), word(&watch.origin));
    format!("{} {state} {:?} desk={origin}{}{stalled}", watch.thread_id, watch.title, pull.unwrap_or_default())
}

async fn is_mochi(boite: &Boite) -> Result<bool> {
    Ok(boite.call::<View>(ThreadParams { thread_id: boite.thread()? }).await?.agent_id.is_some())
}

/// The conversations of the projects, then the others of its desk. Nothing for another agent.
pub async fn list(boite: &Boite) -> Result<Option<Said>> {
    if !is_mochi(boite).await? {
        return Ok(None);
    }
    let thread_id = boite.thread()?;
    let (project, archived) = (boite.args.value::<String>("--project")?, boite.args.has("--archived"));
    let every = project.is_none();
    let asked = ListParams { thread_id, project, archived: archived.then_some(true), machine: None };
    let threads = boite.call::<List>(asked).await?;
    let mut desk = boite.call::<Get>(GetParams { thread_id: Some(thread_id), desk: None }).await?.watches;
    let is_away = |watch: &Watch| matches!(watch.state, WatchState::Archived | WatchState::Done);
    desk.retain(|watch| {
        every && is_away(watch) == archived && threads.iter().all(|thread| thread.id != watch.thread_id)
    });
    let lines = threads.iter().map(line).chain(desk.iter().map(on_desk));
    Ok(Some(Said::new(lines, &json!({ "threads": threads, "desk": desk }))?))
}

fn on(boite: &Boite) -> Result<ReadParams> {
    Ok(ReadParams { thread_id: boite.thread()?, target: boite.named_thread()?, machine: None })
}

pub async fn show(boite: &Boite) -> Result<Said> {
    let detail = boite.call::<Read>(on(boite)?).await?;
    let mut lines = vec![line(&detail.thread)];
    lines.extend(detail.questions.iter().flat_map(ask::lines));
    lines.extend(detail.permissions.iter().map(|asked| {
        let about = asked.description.as_deref().unwrap_or_default();
        format!("permission {}: {} {about}", asked.id, asked.tool_name).trim_end().to_string()
    }));
    lines.push(format!("last answer: {}", detail.last_answer.as_deref().unwrap_or("(none)")));
    Said::new(lines, &detail)
}

async fn act(boite: &Boite, action: Action, said: &str, more: impl FnOnce(&mut ActParams)) -> Result<Said> {
    let mut asked = ActParams { on: on(boite)?, action, title: None, project: None, recovery: None };
    more(&mut asked);
    let acted = boite.call::<Act>(asked).await?;
    Said::new([format!("{said}: {}", line(&acted.thread))], &acted)
}

pub async fn done(boite: &Boite) -> Result<Said> {
    act(boite, Action::Done, "done", |_| {}).await
}

/// Nothing for another agent, which reopens by its own right.
pub async fn unarchive(boite: &Boite) -> Result<Option<Said>> {
    if !is_mochi(boite).await? {
        return Ok(None);
    }
    act(boite, Action::Unarchive, "reopened", |_| {}).await.map(Some)
}

pub async fn rename(boite: &Boite) -> Result<Said> {
    let title = boite.rest(1, "a title after the thread id")?;
    act(boite, Action::Rename, "renamed", |asked| asked.title = Some(title)).await
}

/// A conversation goes on in another project: for the owner, or for the mochi that leads it.
pub async fn go(boite: &Boite, project: &str, target: ThreadId) -> Result<Said> {
    let Some(thread_id) = boite.agent else {
        let projects = boite.call::<projects::List>(Empty {}).await?;
        let project_id = named_project(&projects, project)?;
        let asked = MoveParams { thread_id: target, project_id, stop_background: None };
        let moved = boite.call::<Move>(asked).await?.read()?;
        let lines = [format!("moved: {target}"), format!("project: {project}"), format!("cwd: {}", moved.cwd)];
        return Said::new(lines, &moved);
    };
    let on = ReadParams { thread_id, target, machine: None };
    let asked = ActParams { on, action: Action::Move, title: None, project: Some(project.into()), recovery: None };
    let acted = boite.call::<Act>(asked).await?;
    Said::new([line(&acted.thread)], &acted)
}

pub async fn archive(boite: Boite) -> Result<Said> {
    boite.no_more_than(1)?;
    act(&boite, Action::Archive, "archived", |_| {}).await
}

pub async fn stop(boite: Boite) -> Result<Said> {
    boite.no_more_than(1)?;
    act(&boite, Action::Stop, "stopped", |_| {}).await
}

pub async fn recover(boite: Boite) -> Result<Said> {
    let recovery = match boite.word(1, "check, worktree or folder <project>")? {
        "check" => FolderAction::Check,
        "worktree" => FolderAction::Worktree,
        "folder" => FolderAction::Folder,
        other => bail!("recover takes check, worktree or folder <project>, not {other}"),
    };
    let project = if recovery == FolderAction::Folder { Some(boite.rest(2, "a project")?) } else { None };
    let asked = ActParams { on: on(&boite)?, action: Action::Recover, title: None, project, recovery: Some(recovery) };
    let acted = boite.call::<Act>(asked).await?;
    let said = match &acted.thread.folder_gone {
        Some(gone) => format!("folder still gone: {gone}"),
        None => "recovered".into(),
    };
    Said::new([said, line(&acted.thread)], &acted)
}

pub async fn answer(boite: Boite) -> Result<Said> {
    let on = on(&boite)?;
    let question_id = boite.word(1, "a question id: boite thread show lists them")?.parse();
    let question_id = question_id.ok().context("this is no question id: boite thread show lists them")?;
    let skip = boite.args.has("--skip");
    let (mut option_ids, mut text) = (vec![], None);
    if !skip {
        let questions = boite.call::<Read>(on.clone()).await?.questions;
        let question = questions.iter().find(|question| question.id == question_id);
        let question = question.with_context(|| format!("no pending question {question_id} in {}", on.target))?;
        (option_ids, text) = chosen(question, &boite.args.words[2..], &boite.rest(2, "an option or a text")?)?;
    }
    let asked = AnswerParams { on, question_id, option_ids, text, skip: skip.then_some(true) };
    let done = boite.call::<Answer>(asked).await?;
    Said::new([format!("{}: {question_id}", if skip { "skipped" } else { "answered" })], &done)
}

/// Options by their id or their label, or a text of its own.
fn chosen(question: &Question, words: &[String], whole: &str) -> Result<(Vec<String>, Option<String>)> {
    let find = |word: &str| {
        let is_it = |option: &&api::questions::QuestionOption| {
            option.id == word || option.label.to_lowercase() == word.to_lowercase()
        };
        question.options.iter().find(is_it).map(|option| option.id.clone())
    };
    if let Some(id) = find(whole) {
        return Ok((vec![id], None));
    }
    match words.iter().map(|word| find(word)).collect::<Option<Vec<_>>>() {
        Some(ids) if question.multiple => Ok((ids, None)),
        _ if question.allow_text => Ok((vec![], Some(whole.into()))),
        _ => {
            let known: Vec<_> = question.options.iter().map(|option| option.id.as_str()).collect();
            bail!("question {} expects {}", question.id, known.join(", "))
        }
    }
}
