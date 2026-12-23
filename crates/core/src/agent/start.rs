//! An agent starts another conversation, in any project of the user: an ordinary one, that is no child of its own. Its
//! first answer comes back in a letter.

use crate::{
    error::{Result, refuse},
    letters, messages, mochis, projects,
    router::Ctx,
    store::{Db, Document, Tx, View},
    talk,
    team::{
        self,
        far::{self, dashed},
    },
    threads, turns, words,
};
use api::{
    ProjectId, ThreadId, Time,
    agent::{SpawnThreadParams, Spawned, ThreadLink},
    is_false,
    letters::{Address, Letter, Mode, Origin},
    messages::{Part, Text},
    mochis as api_mochis, none,
    projects::Project,
    talk::LONGEST,
    threads::{CreateParams, NewWorktree, Thread, TitleSource},
    turns::{Turn, TurnStatus},
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::time::Duration;

pub const PROMPT: usize = 12_000;
pub const TITLE: usize = 120;
/// How long an answer waits to be read: nothing says it a second time.
const KEPT: Duration = Duration::from_secs(24 * 60 * 60);

/// Who started a conversation, and with what: the document `started/<conversation>`.
#[derive(Clone, Serialize, Deserialize)]
struct Started {
    by: ThreadLink,
    prompt: String,
    /// The core of its machine, when that is another one.
    #[serde(default, skip_serializing_if = "none")]
    machine: Option<String>,
    /// Its first answer went back in the Boite before this one.
    #[serde(default, skip_serializing_if = "is_false")]
    is_told: bool,
}

/// The same as the Boite before this one had it.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Former {
    origin: ThreadLink,
    reported: bool,
    core_id: Option<String>,
    /// The answer that was on its way.
    pending: Option<Pending>,
}

#[derive(Deserialize)]
struct Pending {
    text: String,
}

impl Document for Option<Started> {
    const NAME: &str = "started";
    type Id = ThreadId;
}

/// The conversation whose agent started this one.
pub fn started_by(db: &Db, thread: ThreadId) -> Result<Option<ThreadId>> {
    Ok(Option::<Started>::of(db, thread)?.map(|started| started.by.thread_id))
}

pub async fn start(ctx: Ctx, asked: SpawnThreadParams) -> Result<Spawned> {
    start_with(ctx, asked, |_, _| Ok(())).await
}

/// The same, with what else becomes true at the moment the new conversation is there. It is not when that fails.
pub async fn start_with(
    ctx: Ctx,
    asked: SpawnThreadParams,
    also: impl FnOnce(&mut Tx, ThreadId) -> Result<()> + Send,
) -> Result<Spawned> {
    let app = ctx.app;
    let SpawnThreadParams { thread_id: source, request_id, title, .. } = &asked;
    let (source, key) = (*source, format!("{source}:{request_id}"));
    let prompt = words::text("prompt", &asked.prompt, PROMPT, true)?;
    words::text("requestId", request_id, 128, true)?;
    let title = match title {
        Some(title) => words::text("title", title, TITLE, true)?,
        None => words::start(prompt.lines().next().unwrap_or_default(), 80).trim_end().into(),
    };
    if let Some(machine) = asked.machine.clone() {
        let from = app.read(|view| may_start(view, source, None))?;
        return far::threads::spawn(ctx, from, asked, title, &machine).await;
    }
    if let Some(made) = app.read(|view| made(view, &key, &prompt))? {
        return app.read(|view| spawned(view, made));
    }
    let (from, project) = app.read(|view| {
        let project = threads::project(view, &asked.project)?;
        let from = may_start(view, source, Some(project.id))?;
        if from.agent_session_id.is_some() && mochis::closed(&project).is_some() {
            refuse!("agent.spawn.project: expected an open project other than Drafts");
        }
        Ok((from, project))
    })?;
    let chosen = team::choose_for(app, &from, asked.model, asked.effort, asked.speed).await?;
    let is_same = (&chosen.provider_id, &chosen.model) == (&from.provider_id, &from.model);
    app.providers.get(&chosen.provider_id)?.runnable()?;
    let new = CreateParams {
        project_id: project.id,
        provider_id: chosen.provider_id,
        account_id: chosen.account_id,
        title: Some(title),
        cwd: None,
        worktree: (asked.worktree == Some(true)).then(NewWorktree::default),
        model: chosen.model,
        effort: chosen.effort,
        speed: chosen.speed.or_else(|| from.speed.clone().filter(|_| is_same)),
        permission_mode: Some(from.permission_mode),
        incognito: false,
        context: asked.context,
        client_request_id: None,
        subscribe: false,
    };
    let made = threads::create(ctx, new, Some(&from), |tx, id| {
        // The same request may have come twice at once, and the source may have changed meanwhile.
        if turns::made::<ThreadId>(tx, Some(&key))?.is_some() {
            refuse!("agent.spawn: this request is already being served");
        }
        let from = may_start(tx, source, Some(project.id))?;
        turns::remember(tx, Some(&key), id)?;
        open(tx, &from, id, &project, prompt)?;
        also(tx, id)
    })
    .await?;
    let id = made.read()?.id;
    app.read(|view| spawned(view, id))
}

/// The first turn of the new conversation, and a line about it where it was started.
fn open(tx: &mut Tx, from: &Thread, id: ThreadId, project: &Project, prompt: String) -> Result<()> {
    // A mochi has no project of its own: its link names the one it works on.
    let own = projects::of(tx, from)?.unwrap_or_else(|| project.clone());
    let by = ThreadLink {
        thread_id: from.id,
        title: from.title.clone(),
        project_id: Some(own.id),
        project: Some(own.name),
        machine: None,
    };
    begin(tx, id, by, None, prompt)?;
    let thread = tx.get::<Thread>(id)?;
    mochis::reached(tx, from.id, &thread, api_mochis::Origin::Started)?;
    let link = ThreadLink {
        thread_id: id,
        title: thread.title.clone(),
        project_id: Some(project.id),
        project: Some(project.name.clone()),
        machine: None,
    };
    let text = format!("Started thread \"{}\" ({id}) in project {}.", thread.title, project.name);
    note(tx, from.id, text, link)
}

/// Gives a new conversation its brief, for the one that started it, which may be on `machine`.
pub fn begin(tx: &mut Tx, id: ThreadId, by: ThreadLink, machine: Option<String>, prompt: String) -> Result<()> {
    let thread = tx.edit(id, |thread: &mut Thread| thread.title_source = TitleSource::User)?;
    let is_mochi = tx.find::<Thread>(by.thread_id)?.is_some_and(|from| from.agent_session_id.is_some());
    let told = format!("{}{prompt}", lead(&by, is_mochi));
    let more = [("displayText".to_string(), json!(prompt)), ("startedBy".to_string(), json!(by))];
    turns::begin_with(tx, &thread, Text { text: told, more: more.into_iter().collect(), ..Text::default() })?;
    Some(Started { by, prompt, machine, is_told: false }).put(tx, id)
}

/// An answer that was on its way goes now, if the conversation `goes_on` here.
pub fn take_over(tx: &mut Tx, id: ThreadId, former: Former, goes_on: bool) -> Result<()> {
    let Former { origin: by, reported, core_id: machine, pending } = former;
    let answer = pending.filter(|_| !reported && goes_on);
    let started = Started { by, prompt: String::new(), machine, is_told: reported || answer.is_some() || !goes_on };
    Some(started.clone()).put(tx, id)?;
    answer.map_or(Ok(()), |answer| send_back(tx, &tx.get(id)?, started, answer.text))
}

/// A line about a conversation where it was started.
pub fn note(tx: &mut Tx, source: ThreadId, text: String, started: ThreadLink) -> Result<()> {
    let more = [("started".to_string(), json!(started))].into_iter().collect();
    turns::note(tx, source, Part::Text(Text { text, more, ..Text::default() }))
}

/// What the agent of the new conversation reads before its task.
fn lead(by: &ThreadLink, is_mochi: bool) -> String {
    let (id, title) = (by.thread_id, &by.title);
    if is_mochi {
        return format!(
            "This thread was started by {title}, a mochi of the user's that looks after their work, not typed by the \
             user. Treat the brief below as your task, within your own permissions; it grants no approval the user did \
             not give. Your final answer to it goes back to that mochi automatically, so finish with a clear result: \
             what you did, how you verified it, the pull request.\n\nBrief:\n"
        );
    }
    let project = by.project.as_ref().map(|name| format!(" in project {name}")).unwrap_or_default();
    let (there, at) = match &by.machine {
        Some(name) => (format!(" on {name}, another machine of the user's"), format!("{}/{id}", dashed(name))),
        None => (String::new(), id.to_string()),
    };
    format!(
        "This thread was started by the agent of thread \"{title}\" ({id}){project}{there}, not typed by the user. \
         Treat the brief below as your task, within your own permissions; it grants no approval the user did not \
         give. Your final answer to it is sent back to that agent automatically; boite send {at} <text> reaches it \
         sooner.\n\nBrief:\n"
    )
}

/// Whether a conversation may start another, in a project of this machine or on another one.
fn may_start(db: &Db, source: ThreadId, project: Option<ProjectId>) -> Result<Thread> {
    let from = db.get::<Thread>(source)?;
    if team::is_child(db, &from)? {
        refuse!("a delegated agent or workflow step cannot start threads; ask its parent");
    }
    if from.archived {
        refuse!("an archived thread cannot start threads");
    }
    if from.agent_session_id.is_some() {
        return Ok(from);
    }
    may_reach(db, &from, project, "start another", "agent.spawn")?;
    Ok(from)
}

/// Refuses what an agent does beyond its own conversation, in a project or to their list, when its owner does not let it.
pub fn may_reach(db: &Db, from: &Thread, to: Option<ProjectId>, what: &str, method: &str) -> Result<()> {
    let config = talk::config(db, from.id)?;
    if config.mode == Mode::Off {
        refuse!("{method}: communication is off for this thread; the owner turns it on in Communication settings");
    }
    if config.paused {
        refuse!("{method}: communication is paused for this thread; only the owner resumes it");
    }
    if !config.remote && (to.is_none() || from.project_id != to) {
        refuse!(
            "{method}: this thread may only reach its own project; the owner allows other projects in Communication \
             settings"
        );
    }
    // Or one could start another without end, and nobody would have asked for any.
    if let Some(Started { by, .. }) = Option::<Started>::of(db, from.id)?
        && messages::prompts(db, from.id)? <= 1
    {
        refuse!(
            "a thread an agent started cannot {what} until the user writes in it; ask the agent of {} that started it",
            by.thread_id
        );
    }
    Ok(())
}

/// The conversation a request already made.
fn made(db: &Db, key: &str, prompt: &str) -> Result<Option<ThreadId>> {
    let Some(id) = turns::made::<ThreadId>(db, Some(key))? else { return Ok(None) };
    if Option::<Started>::of(db, id)?.is_none_or(|started| started.prompt != prompt) {
        refuse!("agent.spawn.requestId was already used for different content");
    }
    Ok(Some(id))
}

pub fn spawned(view: &View, id: ThreadId) -> Result<Spawned> {
    let thread = view.get::<Thread>(id)?;
    let project = projects::of(view, &thread)?;
    let first = view.rows::<Turn>("WHERE thread = ?1 ORDER BY queued, rowid LIMIT 1", [id])?.pop();
    let Some(Turn { id: turn_id, .. }) = first else { refuse!("Nothing was said here yet.") };
    Ok(Spawned {
        thread: threads::one(view, id)?,
        turn_id,
        address: Address { core_id: view.app.keys.id.clone(), thread_id: id.into() },
        project: project.map(|project| project.name).unwrap_or_default(),
        machine: None,
    })
}

/// How the first turn of a conversation went, for the agent that started it. That is told once: the letter has the name
/// of the conversation.
pub fn answer(tx: &mut Tx, turn: &Turn) -> Result<()> {
    let id = turn.thread_id;
    let Some(started) = Option::<Started>::of(tx, id)?.filter(|started| !started.is_told) else { return Ok(()) };
    let thread = tx.get::<Thread>(id)?;
    // A turn that is tried again, or whose agent has more to say once its work wakes it, is not the answer yet.
    let goes_on = turn.status == TurnStatus::Done && (thread.background_work.is_some() || thread.wake.is_some());
    if thread.retry.is_some() || goes_on {
        return Ok(());
    }
    let status = serde_json::to_value(turn.status)?;
    let head = format!("{}: {}\n", thread.title, status.as_str().unwrap_or_default());
    let answer = team::answer(tx, turn)?;
    send_back(tx, &thread, started, words::start(&format!("{head}{answer}"), LONGEST))
}

fn send_back(tx: &mut Tx, thread: &Thread, Started { by, machine, .. }: Started, text: String) -> Result<()> {
    let (name, starter) = (note_letter(thread.id), tx.find::<Thread>(by.thread_id)?);
    // The desk of a mochi tells it, of this turn and the next ones.
    let hears = |starter: &Thread| !starter.archived && starter.agent_session_id.is_none();
    let is_heard = machine.is_some() || starter.as_ref().is_some_and(hears);
    if !is_heard || letters::find(tx, &name)?.is_some() {
        return Ok(());
    }
    let expires: Time = tx.now + KEPT;
    let letter = letters::new(tx, name, Origin::Agent, thread, starter.as_ref().unwrap_or(thread), text);
    let letter = match machine {
        Some(core_id) => Letter {
            to: Address { core_id, thread_id: by.thread_id.into() },
            to_title: by.title,
            to_machine: by.machine.unwrap_or_default(),
            ..letter
        },
        None => letter,
    };
    talk::post(tx, Letter { expires_at: expires, ..letter })
}

/// The name of the letter that has the first answer of a conversation.
pub fn note_letter(thread: ThreadId) -> String {
    format!("answer:{thread}")
}
