//! What a mochi sees and does of the conversations of the projects.
//!
//! It does there what a person would, but to delete one or to allow a tool. A line under the last turn says each time
//! that it was the mochi.

use super::{
    Mochi,
    afar::{self, here::Visitor, wire},
    called, desk, of_thread, pass, wakes,
    words::{cut, text},
};
use crate::{
    asks, contacts,
    error::{Result, refuse},
    group, messages, moves, pulls,
    router::Ctx,
    store::{Db, Tx, View},
    talk, threads, turns, worktrees,
};
use api::{
    Done, ThreadId,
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
use std::path::Path;

pub fn view(view: &View, asked: ThreadParams) -> Result<Viewed> {
    let nobody = |started| Ok(Viewed { agent_id: None, name: None, projects: vec![], started });
    let Some(mochi) = of_thread(view, pass::reader(view, asked.thread_id)?)? else { return nobody(None) };
    if mochi.profile.builtin.is_some() {
        return nobody(Some(desk::all_started(view, mochi.profile.id)?));
    }
    let ward =
        |project: Project| Ward { id: project.id.to_string(), name: project.name, path: project.path, machine: None };
    let mut projects: Vec<_> = projects(view, &mochi)?.into_iter().map(ward).collect();
    projects.extend(afar::wards(view, view.app)?);
    Ok(Viewed { agent_id: Some(mochi.profile.id), name: Some(mochi.profile.own.name), projects, started: None })
}

pub async fn list(ctx: Ctx, asked: ListParams) -> Result<Vec<Row>> {
    match asked.machine.clone() {
        Some(machine) => afar::list(ctx.app, asked, &machine).await,
        None => ctx.app.read(|view| listed(view, &asked)),
    }
}

fn listed(view: &View, asked: &ListParams) -> Result<Vec<Row>> {
    let mochi = called(view, Who { thread_id: Some(asked.thread_id), agent_id: None })?;
    let projects = match &asked.project {
        Some(name) => vec![project(view, &mochi, name)?],
        None => projects(view, &mochi)?,
    };
    rows(view, &projects, asked.archived == Some(true))
}

/// The conversations of some projects, those of the last change first.
pub fn rows(db: &Db, projects: &[Project], archived: bool) -> Result<Vec<Row>> {
    const MOST: usize = 200;
    let sql = "WHERE project = ?1 AND parent IS NULL AND archived = ?2 ORDER BY updated DESC";
    let mut found: Vec<Thread> = vec![];
    for project in projects {
        found.extend(db.rows::<Thread>(sql, (project.id, archived))?);
    }
    found.retain(|thread| thread.agent_session_id.is_none() && !thread.incognito);
    found.sort_by_key(|thread| std::cmp::Reverse(thread.updated_at));
    found.truncate(MOST);
    found.iter().map(|thread| row(db, thread)).collect()
}

/// The projects where a mochi works: those that are there, but for the drafts of its person. One that comes with Boite
/// has its own work.
pub fn projects(db: &Db, mochi: &Mochi) -> Result<Vec<Project>> {
    if mochi.profile.builtin.is_some() { Ok(vec![]) } else { open_projects(db) }
}

pub fn open_projects(db: &Db) -> Result<Vec<Project>> {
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
    if mochi.profile.builtin.is_some() {
        return Ok(is_ordinary(thread) && desk::started(db, mochi.profile.id, thread.id)?);
    }
    is_work(db, thread)
}

/// The work of its person: no mochi, no helper, in a project that is open.
pub fn is_work(db: &Db, thread: &Thread) -> Result<bool> {
    Ok(is_ordinary(thread) && open_projects(db)?.iter().any(|project| Some(project.id) == thread.project_id))
}

fn is_ordinary(thread: &Thread) -> bool {
    thread.agent_session_id.is_none() && thread.parent_thread_id.is_none() && thread.project_id.is_some()
}

/// Who does what a person would in a conversation: a mochi, or one of another machine that looks after the projects here.
#[derive(Clone)]
pub enum Steward {
    Own(Box<Mochi>),
    Visitor(Box<Visitor>),
}

impl Steward {
    /// The mochi that calls.
    fn own(db: &Db, thread: ThreadId) -> Result<Self> {
        Ok(Self::Own(Box::new(called(db, Who { thread_id: Some(thread), agent_id: None })?)))
    }

    /// The same as it is now, if it still is one, and a conversation that it leads.
    pub fn led(&self, db: &Db, what: &str, target: ThreadId) -> Result<(Self, Thread)> {
        let thread = db.find::<Thread>(target)?;
        match self {
            Self::Own(mochi) => {
                let mochi = called(db, Who { thread_id: Some(mochi.thread()), agent_id: None })?;
                match thread {
                    Some(thread) if leads(db, &mochi, &thread)? => Ok((Self::Own(Box::new(mochi)), thread)),
                    _ => refuse!("{target} is not an accessible project conversation"),
                }
            }
            Self::Visitor(visitor) => {
                let visitor = visitor.now(db)?;
                match thread {
                    Some(thread) if visitor.lease.all && is_work(db, &thread)? => {
                        Ok((Self::Visitor(Box::new(visitor)), thread))
                    }
                    _ => refuse!(
                        "{what}.target: {target} is not a thread of the projects available to {} from {} on {}",
                        visitor.lease.name,
                        visitor.machine.card.name,
                        group::own_name()
                    ),
                }
            }
        }
    }

    fn projects(&self, db: &Db) -> Result<Vec<Project>> {
        match self {
            Self::Own(mochi) => projects(db, mochi),
            Self::Visitor(visitor) if !visitor.lease.all => Ok(vec![]),
            Self::Visitor(_) => open_projects(db),
        }
    }

    fn project(&self, db: &Db, asked: &str) -> Result<Project> {
        pick(self.projects(db)?, asked)
    }

    /// What it did stays on its desk, or comes there.
    fn touch(&self, tx: &mut Tx, thread: ThreadId) -> Result<()> {
        match self {
            Self::Own(mochi) => desk::follow(tx, mochi.profile.id, thread, Origin::Touched),
            Self::Visitor(visitor) => visitor.follow(tx, thread, false),
        }
    }

    /// Says in a conversation that a mochi did something there, and not its person.
    fn sign(&self, tx: &mut Tx, thread: &Thread, done: &str, rest: &str) -> Result<()> {
        let who = match self {
            Self::Own(mochi) => format!("{}, a mochi", mochi.name()),
            Self::Visitor(visitor) => {
                format!("{}, a personal mochi on {}", visitor.lease.name, visitor.machine.card.name)
            }
        };
        wakes::remark(tx, thread.id, Text { text: format!("{done} by {who}{rest}."), ..Text::default() })
    }
}

fn project(db: &Db, mochi: &Mochi, asked: &str) -> Result<Project> {
    pick(projects(db, mochi)?, asked)
}

/// One of the projects, by its id, its folder, or its name if it alone has that one.
fn pick(mut projects: Vec<Project>, asked: &str) -> Result<Project> {
    let asked = asked.trim();
    let is_it = |project: &Project| asked == project.id.as_str() || Path::new(asked) == Path::new(&project.path);
    if let Some(found) = projects.iter().position(is_it) {
        return Ok(projects.remove(found));
    }
    projects.retain(|project| project.name.to_lowercase() == asked.to_lowercase());
    match projects.len() {
        0 => refuse!("{asked:?} is no active project; boite projects lists them"),
        1 => Ok(projects.remove(0)),
        many => refuse!(
            { "field": "project", "expected": "one project" },
            "{many} projects are named {asked}; name one by its id or folder"
        ),
    }
}

pub fn row(db: &Db, thread: &Thread) -> Result<Row> {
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

pub async fn read(ctx: Ctx, asked: ReadParams) -> Result<Detail> {
    match &asked.machine {
        Some(machine) => afar::read(ctx.app, asked.clone(), machine).await,
        None => ctx.app.read(|view| {
            let (_, thread) = Steward::own(view, asked.thread_id)?.led(view, "resident.thread", asked.target)?;
            detail(view, &thread)
        }),
    }
}

pub fn detail(db: &Db, thread: &Thread) -> Result<Detail> {
    const LONGEST: usize = 4_000;
    let last = "WHERE thread = ?1 AND data ->> 'finishedAt' IS NOT NULL ORDER BY queued DESC, rowid DESC LIMIT 1";
    let last = db.rows::<Turn>(last, [thread.id])?.pop();
    let answer = last.map(|turn| messages::answer(db, turn.id)).transpose()?.flatten();
    Ok(Detail {
        thread: row(db, thread)?,
        questions: asks::questions(db, Some(thread.id))?,
        permissions: asks::permissions(db, Some(thread.id))?,
        last_answer: answer.map(|answer| cut(&answer, LONGEST)),
        wake: thread.wake.clone(),
    })
}

pub async fn act(ctx: Ctx, asked: ActParams) -> Result<Acted> {
    if let Some(machine) = asked.on.machine.clone() {
        return afar::act(ctx.app, asked, &machine).await;
    }
    let own = ctx.app.read(|view| Steward::own(view, asked.on.thread_id))?;
    Ok(Acted { thread: act_as(ctx, &own, "resident.act", asked).await? })
}

/// Does it for that mochi. Gives how the conversation stands after it.
pub async fn act_as(ctx: Ctx, who: &Steward, what: &str, asked: ActParams) -> Result<Row> {
    let (app, caller, client, target) = (ctx.app, ctx.caller, ctx.client, asked.on.target);
    // These two take a while, and change the journal by themselves.
    let elsewhere = match asked.action {
        Action::Recover => Some(recover(ctx, who, what, &asked).await?),
        Action::Move => Some(go(ctx, who, what, &asked).await?),
        _ => None,
    };
    app.write_for(caller, Some(client), |tx| {
        let (who, thread) = match who.led(tx, what, target) {
            // It was done, and the project was taken back from that machine meanwhile.
            Err(_) if elsewhere.is_some() && matches!(who, Steward::Visitor(_)) => return Ok(wire::hidden(target)),
            led => led?,
        };
        let done = elsewhere.map_or_else(|| change(tx, &thread, &asked), Ok)?;
        if let Some(done) = done {
            let why =
                if asked.action == Action::Recover && !done.ends_with("again") { ": its folder was gone" } else { "" };
            who.sign(tx, &thread, &done, why)?;
        }
        row(tx, &tx.get(thread.id)?)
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
async fn recover(ctx: Ctx, who: &Steward, what: &str, asked: &ActParams) -> Result<Option<String>> {
    let app = ctx.app;
    let (thread_id, action, project_id) = app.read(|view| {
        let (who, thread) = who.led(view, what, asked.on.target)?;
        let Some(action) = asked.recovery else { refuse!("{what}.recovery: expected check, folder or worktree") };
        let named = asked.project.as_ref().filter(|_| action == FolderAction::Folder);
        let project = named.map(|named| who.project(view, named)).transpose()?;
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
async fn go(ctx: Ctx, who: &Steward, what: &str, asked: &ActParams) -> Result<Option<String>> {
    let (thread_id, project) = ctx.app.read(|view| {
        let (who, thread) = who.led(view, what, asked.on.target)?;
        Ok((thread.id, who.project(view, asked.project.as_deref().unwrap_or_default())?))
    })?;
    moves::to_project(ctx, MoveParams { thread_id, project_id: project.id, stop_background: None }).await?;
    Ok(Some(format!("Moved to {}", project.name)))
}

pub async fn answer(ctx: Ctx, asked: AnswerParams) -> Result<Done> {
    if let Some(machine) = asked.on.machine.clone() {
        return afar::answer(ctx.app, asked, &machine).await;
    }
    ctx.app.write_for(ctx.caller, Some(ctx.client), |tx| {
        let own = Steward::own(tx, asked.on.thread_id)?;
        answer_as(tx, &own, "resident.answer", asked)
    })
}

/// Answers in the place of its person.
pub fn answer_as(tx: &mut Tx, who: &Steward, what: &str, asked: AnswerParams) -> Result<Done> {
    let (who, thread) = who.led(tx, what, asked.on.target)?;
    let question = asks::questions(tx, Some(thread.id))?.into_iter().find(|open| open.id == asked.question_id);
    let Some(question) = question.filter(|question| !question.is_for_owner()) else {
        refuse!("{what}.questionId: {} is not a pending question of {}", asked.question_id, thread.id);
    };
    if contacts::is_card(tx, question.id)? {
        refuse!({ "questionId": question.id }, "only the owner answers this card");
    }
    let is_skipped = asked.skip == Some(true);
    let given = QuestionAnswer { option_ids: asked.option_ids, text: asked.text, ..QuestionAnswer::default() };
    let done = asks::answer(tx, question.id, (!is_skipped).then_some(given))?;
    who.touch(tx, thread.id)?;
    let what = if is_skipped { "Question skipped" } else { "Question answered" };
    who.sign(tx, &thread, what, ", not by the user")?;
    Ok(done)
}
