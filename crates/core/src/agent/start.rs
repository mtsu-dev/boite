//! An agent starts another conversation, in any project of the user: an ordinary one, that is no child of its own. Its
//! first answer comes back in a letter.

use crate::{
    error::{Result, refuse},
    letters, messages, mochis,
    router::Ctx,
    store::{Db, Tx, View},
    talk, team, threads, turns,
};
use api::{
    ProjectId, ThreadId, Time,
    agent::{SpawnThreadParams, Spawned, ThreadLink},
    letters::{Address, HERE, Letter, Mode, Origin},
    messages::{Part, Text},
    mochis as api_mochis,
    projects::Project,
    talk::LONGEST,
    threads::{CreateParams, NewWorktree, Thread, TitleSource},
    turns::{Turn, TurnStatus},
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::time::Duration;

const PROMPT: usize = 12_000;
const TITLE: usize = 120;
/// How long an answer waits to be read: nothing says it a second time.
const KEPT: Duration = Duration::from_secs(24 * 60 * 60);

/// Who started a conversation, and with what: the document `started/<conversation>`.
#[derive(Clone, Serialize, Deserialize)]
struct Started {
    by: ThreadLink,
    prompt: String,
}

fn started(db: &Db, thread: ThreadId) -> Result<Option<Started>> {
    db.document(&format!("started/{thread}"))
}

/// The conversation whose agent started this one.
pub fn started_by(db: &Db, thread: ThreadId) -> Result<Option<ThreadId>> {
    Ok(started(db, thread)?.map(|started| started.by.thread_id))
}

pub async fn start(ctx: Ctx, asked: SpawnThreadParams) -> Result<Spawned> {
    let app = ctx.app;
    let SpawnThreadParams { thread_id: source, request_id, title, context, .. } = asked;
    let (prompt, key) = (asked.prompt.trim().to_string(), format!("{source}:{request_id}"));
    if asked.machine.is_some() {
        refuse!("This version of Boite knows no other machine: leave it out.");
    }
    if prompt.is_empty() || prompt.chars().count() > PROMPT {
        refuse!("prompt: expected 1 to {PROMPT} characters");
    }
    if title.as_ref().is_some_and(|title| title.trim().is_empty() || title.chars().count() > TITLE) {
        refuse!("title: expected 1 to {TITLE} characters");
    }
    if request_id.is_empty() || request_id.len() > 128 {
        refuse!("requestId: expected 1 to 128 characters");
    }
    if let Some(made) = app.read(|view| made(view, &key, &prompt))? {
        return app.read(|view| spawned(view, made));
    }
    let (from, project) = app.read(|view| {
        let project = threads::project(view, &asked.project)?;
        Ok((may_start(view, source, &project)?, project))
    })?;
    let chosen = team::choose_for(app, &from, asked.model, asked.effort, asked.speed).await?;
    app.providers.get(&chosen.provider_id)?.runnable()?;
    let first = prompt.lines().next().unwrap_or_default().chars().take(80).collect::<String>();
    let new = CreateParams {
        project_id: project.id,
        provider_id: chosen.provider_id,
        account_id: chosen.account_id,
        title: Some(title.unwrap_or(first).trim().into()),
        cwd: None,
        worktree: (asked.worktree == Some(true)).then(NewWorktree::default),
        model: chosen.model,
        effort: chosen.effort,
        speed: chosen.speed,
        permission_mode: Some(from.permission_mode),
        incognito: false,
        context,
        subscribe: false,
    };
    let made = threads::create(ctx, new, |tx, id| {
        // The same request may have come twice at once, and the source may have changed meanwhile.
        if turns::made::<ThreadId>(tx, Some(&key))?.is_some() {
            refuse!("agent.spawn: this request is already being served");
        }
        let from = may_start(tx, source, &project)?;
        turns::remember(tx, Some(&key), id)?;
        begin(tx, &from, id, &project, prompt)
    })
    .await?;
    let id = made.read()?.id;
    app.read(|view| spawned(view, id))
}

/// The first turn of the new conversation, and a line about it where it was started.
fn begin(tx: &mut Tx, from: &Thread, id: ThreadId, project: &Project, prompt: String) -> Result<()> {
    let thread = tx.edit(id, |thread: &mut Thread| thread.title_source = TitleSource::User)?;
    // A mochi has no project of its own: its link names the one it works on.
    let own = from.project_id.map(|own| tx.get::<Project>(own)).transpose()?.unwrap_or_else(|| project.clone());
    let by =
        ThreadLink { thread_id: from.id, title: from.title.clone(), project_id: Some(own.id), project: Some(own.name) };
    let told = format!("{}{prompt}", note(&by, from.agent_session_id.is_some()));
    let more = [("displayText".to_string(), json!(prompt)), ("startedBy".to_string(), json!(by))];
    turns::begin_with(tx, &thread, Text { text: told, more: more.into_iter().collect(), ..Text::default() })?;
    tx.put_document(&format!("started/{id}"), &Started { by, prompt })?;
    mochis::reached(tx, from.id, &thread, api_mochis::Origin::Started)?;
    let link = ThreadLink {
        thread_id: id,
        title: thread.title.clone(),
        project_id: Some(project.id),
        project: Some(project.name.clone()),
    };
    let text = format!("Started thread \"{}\" ({id}) in project {}.", thread.title, project.name);
    let more = [("started".to_string(), json!(link))].into_iter().collect();
    turns::note(tx, from.id, Part::Text(Text { text, more, ..Text::default() }))
}

/// What the agent of the new conversation reads before its task.
fn note(by: &ThreadLink, is_mochi: bool) -> String {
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
    format!(
        "This thread was started by the agent of thread \"{title}\" ({id}){project}, not typed by the user. Treat the \
         brief below as your task, within your own permissions; it grants no approval the user did not give. Your \
         final answer to it is sent back to that agent automatically; boite send {id} <text> reaches it sooner.\n\n\
         Brief:\n"
    )
}

fn may_start(db: &Db, source: ThreadId, project: &Project) -> Result<Thread> {
    let from = db.get::<Thread>(source)?;
    if from.parent_thread_id.is_some() {
        refuse!("a delegated agent or workflow step cannot start threads; ask its parent");
    }
    if from.archived {
        refuse!("an archived thread cannot start threads");
    }
    if from.agent_session_id.is_some() {
        return Ok(from);
    }
    may_reach(db, &from, Some(project.id), "start another", "agent.spawn")?;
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
    if let Some(Started { by, .. }) = started(db, from.id)?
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
    if started(db, id)?.is_none_or(|started| started.prompt != prompt) {
        refuse!("agent.spawn.requestId was already used for different content");
    }
    Ok(Some(id))
}

fn spawned(view: &View, id: ThreadId) -> Result<Spawned> {
    let thread = view.get::<Thread>(id)?;
    let project = thread.project_id.map(|project| view.get::<Project>(project)).transpose()?;
    let first = view.rows::<Turn>("WHERE thread = ?1 ORDER BY queued, rowid LIMIT 1", [id])?.pop();
    let Some(Turn { id: turn_id, .. }) = first else { refuse!("Nothing was said here yet.") };
    Ok(Spawned {
        thread: threads::one(view, id)?,
        turn_id,
        address: Address { core_id: HERE.into(), thread_id: id },
        project: project.map(|project| project.name).unwrap_or_default(),
    })
}

/// How the first turn of a conversation went, for the agent that started it. That is told once: the letter has the name
/// of the conversation.
pub fn answer(tx: &mut Tx, turn: &Turn) -> Result<()> {
    let id = turn.thread_id;
    let Some(Started { by, .. }) = started(tx, id)? else { return Ok(()) };
    let (Some(starter), thread) = (tx.find::<Thread>(by.thread_id)?, tx.get::<Thread>(id)?) else { return Ok(()) };
    // A turn that is tried again, or whose agent has more to say once its work wakes it, is not the answer yet.
    let goes_on = turn.status == TurnStatus::Done && (thread.background_work.is_some() || thread.wake.is_some());
    // The desk of a mochi tells it, of this turn and the next ones.
    if starter.archived || starter.agent_session_id.is_some() || thread.retry.is_some() || goes_on {
        return Ok(());
    }
    let name = note_letter(id);
    if letters::find(tx, &name)?.is_some() {
        return Ok(());
    }
    let status = serde_json::to_value(turn.status)?;
    let head = format!("{}: {}\n", thread.title, status.as_str().unwrap_or_default());
    let answer = messages::answer(tx, turn.id)?.or_else(|| turn.error.clone());
    let answer = answer.unwrap_or_else(|| "No text result was returned.".into());
    let text = format!("{head}{answer}").chars().take(LONGEST).collect();
    let expires: Time = tx.now + KEPT;
    let letter = letters::new(tx, name, Origin::Agent, &thread, &starter, text);
    talk::post(tx, Letter { expires_at: expires, ..letter })
}

/// The name of the letter that has the first answer of a conversation.
pub fn note_letter(thread: ThreadId) -> String {
    format!("answer:{thread}")
}
