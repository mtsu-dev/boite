//! What a mochi sees and does of the conversations of the projects.
//!
//! It does there what a person would, but to delete one or to allow a tool. A line under the last turn says each time
//! that it was the mochi.

use super::{
    Mochi, called, desk, of_thread, pass, wakes,
    words::{cut, text},
};
use crate::{
    asks, contacts,
    error::{Result, refuse},
    messages, moves, pulls,
    router::Ctx,
    store::{Db, Tx, View},
    talk, threads, turns, worktrees,
};
use api::{
    Done,
    messages::Text,
    mochis::{Origin, Who},
    moves::MoveParams,
    projects::{Project, ProjectKind},
    pulls::Badge,
    questions::QuestionAnswer,
    residents::{ActParams, Acted, Action, AnswerParams, Detail, ListParams, ReadParams, Row, Viewed, Ward},
    threads::{ArchiveParams, Thread, ThreadParams},
    turns::{StopParams, Turn},
    worktrees::{FolderAction, RecoverParams},
};
use serde_json::json;

pub fn view(view: &View, asked: ThreadParams) -> Result<Viewed> {
    let nobody = |started| Ok(Viewed { agent_id: None, name: None, projects: vec![], started });
    let Some(mochi) = of_thread(view, pass::reader(view, asked.thread_id)?)? else { return nobody(None) };
    if mochi.profile.builtin.is_some() {
        return nobody(Some(desk::all_started(view, mochi.profile.id)?));
    }
    let ward =
        |project: Project| Ward { id: project.id.to_string(), name: project.name, path: project.path, machine: None };
    let projects = projects(view, &mochi)?.into_iter().map(ward).collect();
    Ok(Viewed { agent_id: Some(mochi.profile.id), name: Some(mochi.profile.own.name), projects, started: None })
}

pub fn list(view: &View, asked: ListParams) -> Result<Vec<Row>> {
    const MOST: usize = 200;
    refuse_elsewhere(asked.machine.as_ref())?;
    let mochi = called(view, Who { thread_id: Some(asked.thread_id), agent_id: None })?;
    let projects = match &asked.project {
        Some(name) => vec![project(view, &mochi, name)?],
        None => projects(view, &mochi)?,
    };
    let sql = "WHERE project = ?1 AND parent IS NULL AND archived = ?2 ORDER BY updated DESC";
    let mut found: Vec<Thread> = vec![];
    for project in projects {
        found.extend(view.rows::<Thread>(sql, (project.id, asked.archived == Some(true)))?);
    }
    found.retain(|thread| thread.agent_session_id.is_none() && !thread.incognito);
    found.sort_by_key(|thread| std::cmp::Reverse(thread.updated_at));
    found.truncate(MOST);
    found.iter().map(|thread| row(view, thread)).collect()
}

/// The projects where a mochi works: those that are there, but for the drafts of its person. One that comes with Boite
/// has its own work.
pub fn projects(db: &Db, mochi: &Mochi) -> Result<Vec<Project>> {
    if mochi.profile.builtin.is_some() {
        return Ok(vec![]);
    }
    db.rows(
        "WHERE NOT coalesce(data ->> 'archived', 0) AND coalesce(data ->> 'kind', '') <> 'drafts' ORDER BY rowid",
        [],
    )
}

/// Why a mochi works in no conversation of a project, if so.
pub fn closed(project: &Project) -> Option<String> {
    if project.kind == Some(ProjectKind::Drafts) {
        return Some(format!("{} is the Drafts folder: a mochi starts no thread there", project.path));
    }
    let is_archived = project.archived == Some(true);
    is_archived.then(|| {
        format!("the project {} is archived: a mochi starts threads there once the owner restores it", project.name)
    })
}

/// Whether a mochi does in a conversation what its person would.
pub fn leads(db: &Db, mochi: &Mochi, thread: &Thread) -> Result<bool> {
    if thread.agent_session_id.is_some() || thread.parent_thread_id.is_some() || thread.project_id.is_none() {
        return Ok(false);
    }
    if mochi.profile.builtin.is_some() {
        return desk::started(db, mochi.profile.id, thread.id);
    }
    Ok(projects(db, mochi)?.iter().any(|project| Some(project.id) == thread.project_id))
}

/// One of the projects, by its id or its name.
fn project(db: &Db, mochi: &Mochi, asked: &str) -> Result<Project> {
    let asked = asked.trim();
    let is_it = |project: &Project| asked == project.id.as_str() || project.name.eq_ignore_ascii_case(asked);
    match projects(db, mochi)?.into_iter().find(is_it) {
        Some(project) => Ok(project),
        None => refuse!("{asked:?} is no active project; boite projects lists them"),
    }
}

fn row(db: &Db, thread: &Thread) -> Result<Row> {
    let project = thread.project_id.map(|id| db.find::<Project>(id)).transpose()?.flatten();
    Ok(Row {
        id: thread.id,
        title: thread.title.clone(),
        project_id: thread.project_id,
        project: project.map(|project| project.name),
        status: thread.status,
        archived: thread.archived,
        done: (thread.archived && thread.done_at.is_some()).then_some(true),
        branch: thread.branch.clone(),
        questions: asks::questions(db, Some(thread.id))?.len(),
        permissions: asks::permissions(db, Some(thread.id))?.len(),
        pull_request: pulls::shown(db, thread.id)?.map(|pull| Badge {
            number: pull.number,
            url: pull.url,
            state: pull.state,
        }),
        updated_at: thread.updated_at,
        last_completed_at: talk::last_completed(db, thread.id)?,
        folder_gone: thread.folder_gone.as_ref().map(|gone| gone.path.clone()),
        machine: None,
    })
}

fn refuse_elsewhere(machine: Option<&String>) -> Result<()> {
    if machine.is_some() {
        refuse!("This version of Boite knows no other machine: leave it out.");
    }
    Ok(())
}

/// The mochi that calls, and a conversation that it leads.
fn led(db: &Db, asked: &ReadParams) -> Result<(Mochi, Thread)> {
    refuse_elsewhere(asked.machine.as_ref())?;
    let mochi = called(db, Who { thread_id: Some(asked.thread_id), agent_id: None })?;
    match db.find::<Thread>(asked.target)? {
        Some(thread) if leads(db, &mochi, &thread)? => Ok((mochi, thread)),
        _ => refuse!("{} is not an accessible project conversation", asked.target),
    }
}

pub fn read(view: &View, asked: ReadParams) -> Result<Detail> {
    const LONGEST: usize = 4_000;
    let (_, thread) = led(view, &asked)?;
    let last = "WHERE thread = ?1 AND data ->> 'finishedAt' IS NOT NULL ORDER BY queued DESC, rowid DESC LIMIT 1";
    let last = view.rows::<Turn>(last, [thread.id])?.pop();
    let answer = last.map(|turn| messages::answer(view, turn.id)).transpose()?.flatten();
    Ok(Detail {
        thread: row(view, &thread)?,
        questions: asks::questions(view, Some(thread.id))?,
        permissions: asks::permissions(view, Some(thread.id))?,
        last_answer: answer.map(|answer| cut(&answer, LONGEST)),
        wake: thread.wake,
    })
}

pub async fn act(ctx: Ctx, asked: ActParams) -> Result<Acted> {
    let (app, caller, client) = (ctx.app, ctx.caller, ctx.client);
    // These two take a while, and change the journal by themselves.
    let elsewhere = match asked.action {
        Action::Recover => Some(recover(ctx, &asked).await?),
        Action::Move => Some(go(ctx, &asked).await?),
        _ => None,
    };
    app.write_for(caller, Some(client), |tx| {
        let (mochi, thread) = led(tx, &asked.on)?;
        let done = elsewhere.map_or_else(|| change(tx, &thread, &asked), Ok)?;
        if let Some(done) = done {
            let why =
                if asked.action == Action::Recover && !done.ends_with("again") { ": its folder was gone" } else { "" };
            sign(tx, &mochi, &thread, &done, why)?;
        }
        Ok(Acted { thread: row(tx, &tx.get(thread.id)?)? })
    })
}

/// What was done, if anything.
fn change(tx: &mut Tx, thread: &Thread, asked: &ActParams) -> Result<Option<String>> {
    let thread_id = thread.id;
    let mut away = |archived, only_if_idle| {
        threads::archive(tx, ArchiveParams { thread_id, archived: Some(archived), only_if_idle }).map(drop)
    };
    let done = match asked.action {
        Action::Archive => away(true, false).map(|()| "Archived")?,
        Action::Unarchive => away(false, false).map(|()| "Unarchived")?,
        Action::Done => away(true, true).map(|()| "Marked done")?,
        Action::Stop => {
            let stopped = turns::stop_one(tx, StopParams { thread_id, expected_turn_id: None })?.stopped;
            return Ok(stopped.then(|| "Stopped".into()));
        }
        Action::Rename => {
            let title = text("title", asked.title.as_deref().unwrap_or_default(), 120, true)?;
            threads::update(tx, serde_json::from_value(json!({ "threadId": thread_id, "title": title }))?)?;
            return Ok(Some(format!("Renamed {title:?}")));
        }
        Action::Move | Action::Recover => return Ok(None),
    };
    Ok(Some(done.into()))
}

/// Gives a conversation a folder to work in again.
async fn recover(ctx: Ctx, asked: &ActParams) -> Result<Option<String>> {
    let app = ctx.app;
    let (thread_id, action, project_id) = app.read(|view| {
        let (mochi, thread) = led(view, &asked.on)?;
        let Some(action) = asked.recovery else { refuse!("resident.act.recovery: expected check, folder or worktree") };
        let named = asked.project.as_ref().filter(|_| action == FolderAction::Folder);
        let project = named.map(|named| project(view, &mochi, named)).transpose()?;
        Ok((thread.id, action, project.map(|project| project.id)))
    })?;
    let recovered = worktrees::recover(ctx, RecoverParams { thread_id, action, project_id }).await;
    let thread = app.read(|view| view.get::<Thread>(thread_id))?;
    if action == FolderAction::Check && thread.folder_gone.is_some() {
        return Ok(None);
    }
    recovered?;
    Ok(Some(match action {
        FolderAction::Check => "Folder found again".into(),
        FolderAction::Folder | FolderAction::Worktree => format!("Moved to {}", thread.cwd),
        FolderAction::Unknown => return Ok(None),
    }))
}

/// Has a conversation go on in another project.
async fn go(ctx: Ctx, asked: &ActParams) -> Result<Option<String>> {
    let (thread_id, project) = ctx.app.read(|view| {
        let (mochi, thread) = led(view, &asked.on)?;
        Ok((thread.id, project(view, &mochi, asked.project.as_deref().unwrap_or_default())?))
    })?;
    moves::to_project(ctx, MoveParams { thread_id, project_id: project.id, stop_background: None }).await?;
    Ok(Some(format!("Moved to {}", project.name)))
}

/// Says in a conversation that its mochi did something there, and not its person.
fn sign(tx: &mut Tx, mochi: &Mochi, thread: &Thread, done: &str, rest: &str) -> Result<()> {
    let text = format!("{done} by {}, a mochi{rest}.", mochi.name());
    wakes::remark(tx, thread.id, Text { text, ..Text::default() })
}

pub fn answer(tx: &mut Tx, asked: AnswerParams) -> Result<Done> {
    let (mochi, thread) = led(tx, &asked.on)?;
    let question = asks::questions(tx, Some(thread.id))?.into_iter().find(|open| open.id == asked.question_id);
    let Some(question) = question.filter(|question| !question.is_for_owner()) else {
        refuse!("resident.answer.questionId: {} is not a pending question of {}", asked.question_id, thread.id);
    };
    if contacts::is_card(tx, question.id)? {
        refuse!({ "questionId": question.id }, "only the owner answers this card");
    }
    let is_skipped = asked.skip == Some(true);
    let given = QuestionAnswer { option_ids: asked.option_ids, text: asked.text, ..QuestionAnswer::default() };
    let done = asks::answer(tx, question.id, (!is_skipped).then_some(given))?;
    desk::follow(tx, mochi.profile.id, thread.id, Origin::Touched)?;
    let what = if is_skipped { "Question skipped" } else { "Question answered" };
    sign(tx, &mochi, &thread, what, ", not by the user")?;
    Ok(done)
}
